use super::*;

fn filtered_append(body: &[Stmt]) -> Option<Block> {
    let (last, prefix) = body.split_last()?;
    let Stmt::If { condition, then_body, else_branch: None } = last else { return None };
    let [push @ Stmt::Expr(Value { value: Expr::Call {
        target: Target::Builtin(Builtin::Push), .. }, .. })] = then_body.as_slice() else { return None };
    if !expressions::stackable(condition) { return None; }
    let mut skip = condition.clone();
    match &mut skip.value {
        Expr::Binary { op, .. } if *op == Token::NotEq => *op = Token::EqEq,
        Expr::Binary { op, .. } if *op == Token::EqEq => *op = Token::NotEq,
        _ => skip.value = Expr::Unary { op: Token::Not, operand: Box::new(condition.clone()) },
    }
    let mut steps = prefix.to_vec();
    steps.push(Stmt::If { condition: skip, then_body: vec![Stmt::Continue], else_branch: None });
    steps.push(push.clone());
    Some(steps)
}

fn consumer(rest: &mut Block, id: Local) -> Option<(Slot,Option<[u8;4]>)> {
    let (first,after)=rest.split_first_mut()?;

    let value=match first {
        Stmt::Decl {value,..} | Stmt::TupleDecl {value,..} | Stmt::Expr(value) |
        Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => value,
        Stmt::Return(values) if values.len() == 1 => &mut values[0],
        Stmt::Assign { target, value } if !references(target, id) => value,
        _ => return None,
    };
    if analysis::uses(value, id) != 1 { return None; }
    let layout = replace_encoding(value, id)?;
    let mut valid = true;
    for stmt in after {
        analysis::values_mut(stmt, &mut |v| {
            if references(v, id) && (analysis::uses(v, id) != 1 || replace_encoding(v, id).as_ref() != Some(&layout)) {
                valid = false;
            }
        });
    }
    valid.then_some(layout)
}

fn replace_encoding(input: &mut Value, id: Local) -> Option<(Slot, Option<[u8; 4]>)> {
    match &mut input.value {
        Expr::Cast { value, .. } => replace_encoding(value, id),
        Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } =>
            replace_encoding(&mut args[2], id),
        Expr::Call { target: Target::Builtin(Builtin::Keccak | Builtin::Len), args, .. } =>
            replace_encoding(&mut args[0], id),
        Expr::Call { target: Target::Encode { slots, selector }, args, .. } => {
            let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
            if analysis::local(&args[0]) != Some(id) { return None; }
            let result = ((**elem).clone(), *selector);
            input.value = Expr::Local(id);
            Some(result)
        }
        _ => None,
    }
}

struct RecordLoop<'a> {
    at: usize,
    id: Local,
    fields: &'a [Value],
    steps: Block,
}

fn starts_empty(prefix: &[Stmt], id: Local) -> bool {
    for stmt in prefix.iter().rev() {
        match stmt {
            Stmt::Decl { binding, value } if *binding == id => {
                return matches!(&value.value, Expr::Array(items) if items.is_empty());
            }
            Stmt::Decl { value, .. } if expressions::stackable(value) => continue,
            _ => return false,
        }
    }
    false
}

impl<'a> RecordLoop<'a> {
    fn parse(scope: &Scope, prefix: &[Stmt], body: &'a Block) -> Option<Self> {
        let (at, args) = body.iter().enumerate().find_map(|(index, stmt)| match stmt {
            Stmt::Expr(Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Push), args, ..
            }, .. }) => Some((index, args)),
            _ => None,
        })?;
        let id = analysis::local(&args[0])?;
        let Expr::Call { target: Target::Constructor, args: fields, .. } = &args[1].value else {
            return None;
        };
        if references(&args[1], id) || !starts_empty(prefix, id) { return None; }
        let mut steps = body.clone();
        steps.remove(at);
        if analysis::escapes(&steps, &[id]) || !heap::heap_neutral(scope, &steps) {
            return None;
        }
        Some(Self { at, id, fields, steps })
    }
}

struct OutputGate<'a> {
    key: Local,
    input: &'a Value,
    fallback: &'a [u8],
    op: u8,
}

struct OutputChoice<'a> {
    gate: OutputGate<'a>,
    encoded: Value,
    native: Value,
    native_op: u8,
}

impl<'a> OutputGate<'a> {
    fn split(body: &'a [Stmt]) -> Option<(Self, &'a [Stmt])> {
        let [Stmt::Decl { binding, value }, Stmt::If { condition, then_body, else_branch: None },
             rest @ .., default] = body else { return None };
        if value.ty != Ty::Uint || !mutation::scalar(value) { return None; }
        let (out, op) = exit(default)?;
        if out.ty != Ty::Bytes { return None; }
        let fallback = literal(out)?;
        let Expr::Binary { op: test, left, right, .. } = &condition.value else { return None };
        if analysis::local(left) != Some(*binding) || small(right)? != 0 { return None; }
        let build = match test {
            Token::NotEq | Token::Gt if rest.is_empty() => then_body.as_slice(),
            Token::EqEq | Token::Le => {
                let [early] = then_body.as_slice() else { return None };
                let (bytes, action) = exit(early)?;
                if action != op || bytes.ty != Ty::Bytes || literal(bytes)? != fallback { return None; }
                rest
            }
            _ => return None,
        };
        Some((Self { key: *binding, input: value, fallback, op }, build))
    }

    fn choice(self, plan: &VariableRecord<'_>) -> Option<OutputChoice<'a>> {
        if !plan.rest.is_empty() { return None; }
        let tag = |test: &Value| {
            let (x, y) = operands(test, Token::EqEq)?;
            let value = if analysis::local(x) == Some(self.key) { y }
                else if analysis::local(y) == Some(self.key) { x } else { return None };
            (small(value)? != 0).then(|| value.clone())
        };
        let encoded = tag(plan.guard?)?;
        let (condition, native_op) = plan.native?;
        let native = tag(condition)?;
        if dce::same_scalar(&encoded, &native) { return None; }
        Some(OutputChoice { gate: self, encoded, native, native_op })
    }
}

struct SelectedTails<'a> {
    choice: Option<OutputChoice<'a>>,
    lanes: Vec<(Local, u32)>,
    count: Local,
    index: Local,
    filter: Option<(u32, u32)>,
    data: &'a [u8],
    start: Local,
    length: Value,
    fields: Vec<Value>,
    tail: usize,
    selector: Option<[u8; 4]>,
    op: u8,
    hash: bool,
    send: Option<batches::Submission>,
    override_field: Option<(usize, Value, Value)>,
}

fn skipped_residue(value: &Value, id: Local) -> Option<(u32,u32)> {
    let Expr::Binary { op: Token::EqEq, left, right, .. } = &value.value else { return None };
    let residue = number(literal(right)?)? as u32;
    let Expr::Binary { op: Token::Percent, left, right, .. } = &left.value else { return None };
    let period = number(literal(right)?)? as u32;
    (analysis::local(left) == Some(id) && period >= 2 && residue < period).then_some((period, residue))
}

impl<'a> SelectedTails<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        let (gate, body) = match OutputGate::split(body) {
            Some((gate, inner)) => (Some(gate), inner),
            None => (None, body),
        };
        let pos = body.iter().position(|s| matches!(s,Stmt::While(_)))?;
        let prefix = &body[..pos];
        let [Stmt::While(loop_body), rest @ ..] = &body[pos..] else { return None };
        let normalized = filtered_append(loop_body);
        let body = normalized.as_ref().unwrap_or(loop_body);
        let RecordLoop { at, id, fields, mut steps } = RecordLoop::parse(&Scope::default(),prefix,body)?;
        if at != steps.len() || !matches!(steps.get(1),Some(Stmt::Assign { .. })) { return None; }
        let Stmt::Decl { binding: index, .. } = prefix.last()? else { return None };
        let filter = if let Some(Stmt::If { condition, then_body, else_branch: None }) = steps.last()
            && matches!(then_body.as_slice(), [Stmt::Continue])
        {
            let filter = skipped_residue(condition, *index)?;
            steps.pop();
            Some(filter)
        } else { None };
        let mut override_field = None;
        if let [.., Stmt::Decl { binding, .. }, Stmt::If { condition, then_body, else_branch: None }] = steps.as_slice()
            && let [Stmt::Assign { target, value }] = then_body.as_slice()
            && analysis::local(target) == Some(*binding)
            && mutation::scalar(condition) && mutation::scalar(value)
        {
            let field = fields.iter().position(|v| analysis::local(v) == Some(*binding))?;
            if fields.iter().enumerate().any(|(i,v)| i!=field && references(v,*binding)) { return None; }
            override_field = Some((field,condition.clone(),value.clone()));
            steps.pop();
        }
        let count = batch_count(prefix,&steps)?;
        let mut send = None;
        let (plan, hash) = if let Some(plan) = VariableRecord::parse(fields,rest,id) {
            if plan.guard.is_some() != gate.is_some() { return None; }
            (plan,false)
        } else if matches!(rest, [Stmt::TupleDecl { .. }, ..] | [Stmt::Decl { .. }, Stmt::TupleDecl { .. }, ..]) {
            let mut tail = rest.to_vec();
            let (Slot::Tuple(slots),selector) = consumer(&mut tail,id)? else { return None };
            let (input,call) = match tail.as_slice() {
                [Stmt::Decl { binding, value }, rest @ ..] if analysis::local(value) == Some(id) => (*binding,rest),
                rest => (id,rest),
            };
            send = Some(batches::Submission::direct(call,input)?);
            (VariableRecord::from_fields(fields,&slots,selector,Destination::Exit(RETURN))?,false)
        } else {
            let [last] = rest else { return None };
            let (result, op) = exit(last)?;
            let Expr::Cast { value, .. } = &result.value else { return None };
            if result.ty != Ty::Uint { return None; }
            let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &value.value else { return None };
            let Expr::Call { target: Target::Encode { slots, selector }, args, .. } = &args[0].value else { return None };
            let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
            let Slot::Tuple(slots) = elem.as_ref() else { return None };
            if analysis::local(&args[0]) != Some(id) { return None; }
            (VariableRecord::from_fields(fields, slots, *selector, Destination::Exit(op))?, true)
        };
        let Destination::Exit(op) = plan.destination else { return None };
        if plan.multiple || fields.len() > 32 { return None; }
        let start = analysis::local(plan.from)?;
        let facts = SliceFacts { prefix, steps: &steps };
        let data = prefix.iter().find_map(|stmt| match stmt {
            Stmt::Decl { binding, value } if *binding == plan.source => literal(value),
            _ => None,
        })?;
        if data.len() > 65536 { return None; }
        let mut lanes = Vec::new();
        for stmt in prefix {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if [id,*index,plan.source].contains(binding) { continue; }
            lanes.push((*binding,input_byte(value)?));
        }
        if ![count,start].iter().all(|id| lanes.iter().any(|(key,_)| key == id)) { return None; }
        let mut replacements = Vec::new();
        for stmt in &steps[2..] {
            let checked = facts.checked_step(stmt);
            let Stmt::Decl { binding, value } = checked.as_ref().unwrap_or(stmt) else { return None };
            if !mutation::scalar(value) { return None; }
            let mut value = value.clone();
            substitute(&mut value,&replacements);
            let mut nodes = 0;
            analysis::visit(&value, &mut |_| nodes += 1);
            if nodes > 48 { return None; }
            replacements.push((*binding,value));
        }
        let mut fields = fields.to_vec();
        let mut length = plan.len.clone();
        if let Expr::Binary { op: Token::Minus, right, .. } = &mut length.value
            && let Expr::Binary { op: Token::Percent, right, check_divisor, .. } = &mut right.value
            && facts.positive_sum(right)
        {
            *check_divisor = false;
        }
        for (i,field) in fields.iter_mut().enumerate() {
            let value = if i == plan.bytes { &mut length } else { field };
            substitute(value,&replacements);
            let mut valid = mutation::scalar(value);
            let mut nodes = 0;
            analysis::visit(value, &mut |v| {
                nodes += 1;
                if let Expr::Local(id) = v {
                    valid &= id == index || lanes.iter().any(|(key,_)| key == id);
                }
            });
            if !valid || nodes > 64 { return None; }
        }
        if let Some((field,condition,replacement)) = &mut override_field {
            if *field == plan.bytes || fields[*field].ty != Ty::Uint || !matches!(fields[*field].value,Expr::Binary { .. }) {
                return None;
            }
            for value in [condition,replacement] {
                substitute(value,&replacements);
                let mut valid = true;
                analysis::visit(value, &mut |expr| {
                    if let Expr::Local(id) = expr { valid &= id == index || lanes.iter().any(|(key,_)| key==id); }
                });
                if !valid { return None; }
            }
        }
        let choice = if let Some(gate) = gate {
            if filter.is_some() || override_field.is_some() { return None; }
            Some(gate.choice(&plan)?)
        } else { None };
        let mut plan = Self { lanes, choice, count, index: *index, filter, data, start, length, fields,
            tail: plan.bytes, selector: plan.selector, op, hash, send, override_field };
        if (plan.send.is_some() || plan.override_field.is_some())
            && (plan.filter.is_some() || plan.modular_width().is_none()) { return None; }
        if let Some((width,trim)) = plan.modular_width() {
            plan.lanes.sort_by_key(|(id,_)| if *id == width { 0 } else if *id == trim { 1 } else { 2 });
        }
        Some(plan)
    }

    fn modular_width(&self) -> Option<(Local,Local)> {
        let (width,cut) = operands(&self.length,Token::Minus)?;
        let (factor,divisor) = operands(cut,Token::Percent)?;
        let (trim,index) = operands(factor,Token::Star)?;
        let (base,one) = operands(divisor,Token::Plus)?;
        let width = analysis::local(width)?;
        let trim = analysis::local(trim)?;
        if analysis::local(index) != Some(self.index) || analysis::local(base) != Some(width)
            || small(one)? != 1 || ![trim,width].iter().all(|id| self.lanes.iter().any(|(key,_)| key == id))
        { return None; }
        Some((width,trim))
    }

    fn width(&self) -> u32 {
        self.fields.len() as u32 * 32
    }

    fn header(&self, a: &Asm) {
        if let Some(sig) = self.selector { a.push(&sig); }
        a.push_word(32);
    }

    fn finish(&self, a: &Asm, start: u32, length: Reg) {
        if self.hash {
            a.push(&start.to_be_bytes());
            a.dup(length,4);
            a.op(SHA3);
        } else {
            a.push_length(length);
            a.pair(start-4,4,SWAP);
        }
    }
}

impl Generator<'_> {
    pub(in crate::codegen) fn single_tail_entry(&self, body: &[Stmt]) -> Result<bool> {
        if let Some(plan) = ConsecutiveEntry::parse(body) {
            self.consecutive_entry(plan)?;
            return Ok(true);
        }
        if self.literal_tails(body)? { return Ok(true); }
        let Some(plan) = SelectedTails::parse(body) else { return Ok(false) };
        let guard = if let Some(choice) = &plan.choice {
            let fallback = self.select_output(&plan, choice)?;
            Some((choice.gate.input, &choice.encoded, fallback))
        } else { None };
        self.emit_tails(&plan, guard)?;
        Ok(true)
    }

    fn literal_tails(&self, body: &[Stmt]) -> Result<bool> {
        let [prefix @ ..,Stmt::While(entries),last] = body else { return Ok(false) };
        let Some((value,op)) = exit(last) else { return Ok(false) };
        let Expr::Call { target: Target::Encode { slots,selector },args,.. } = &value.value
            else { return Ok(false) };
        let [Slot::Array(elem,None)] = slots.as_slice() else { return Ok(false) };
        let Slot::Tuple(slots) = elem.as_ref() else { return Ok(false) };
        let Some(RecordLoop { at,id,fields,steps }) = RecordLoop::parse(&Scope::default(),prefix,entries)
            else { return Ok(false) };
        let Some(count) = batch_count(prefix,&steps) else { return Ok(false) };
        let Some(Stmt::Decl { binding:index,.. }) = prefix.last() else { return Ok(false) };
        if !elem.dynamic() || analysis::local(&args[0]) != Some(id)
            || at != steps.len() || !matches!(steps.get(1),Some(Stmt::Assign{..}))
        { return Ok(false); }
        let mut inputs = Vec::new();
        for stmt in prefix {
            let Stmt::Decl { binding,value } = stmt else { return Ok(false) };
            if *binding == id || binding == index { continue; }
            let Some(byte) = input_byte(value) else { return Ok(false) };
            inputs.push((*binding,byte));
        }
        if !inputs.iter().any(|(key,_)| *key == count) { return Ok(false); }
        let facts = SliceFacts { prefix, steps:&steps };
        let mut vars = Vec::new();
        for stmt in &steps[2..] {
            let checked = facts.checked_step(stmt);
            let Stmt::Decl { binding,value } = checked.as_ref().unwrap_or(stmt) else { return Ok(false) };
            if !mutation::scalar(value) { return Ok(false); }
            let mut value = value.clone();
            substitute(&mut value,&vars);
            let mut nodes = 0;
            analysis::visit(&value, &mut |_| nodes+=1);
            if nodes > 48 { return Ok(false); }
            vars.push((*binding,value));
        }
        let mut fields = fields.to_vec();
        for field in &mut fields {
            resolve(field,&HashMap::new());
            if literal(field).is_none() && !mutation::scalar(field) { return Ok(false); }
            substitute(field,&vars);
        }
        let mut layout = Layout { data:Vec::new(),words:Vec::new() };
        if layout.fields(slots,&fields,&[]).is_none() || layout.len()? > 65536
            || !layout.words.windows(2).all(|w| w[0].0 < w[1].0) { return Ok(false); }
        let a = &self.a;
        let raw = a.peak();
        let mut scope = Scope::default();
        a.op(CALLVALUE);
        for (pos,(id,lane)) in inputs.iter().enumerate() {
            a.push(&[0;31]);
            a.pair(raw+lane,1,DUP);
            scope.vars.insert(*id,raw+32+pos as u32*32);
        }
        let count = scope.vars[&count];
        let cursor = raw+32+inputs.len() as u32*32;
        let offset = cursor+32;
        let stop = offset+32;
        let length = stop+32;
        let total = length+32;
        let out = total+32;
        let width = layout.len()?;
        let header = if selector.is_some() { 68 } else { 64 };
        scope.vars.insert(*index,cursor);
        a.push_word(1);
        a.dup(count,32);
        a.push_word(32);
        a.op(MUL);
        a.dup(count,32);
        a.push_word(32+width);
        a.op(MUL);
        a.dup(stop,32);
        a.push_word(header);
        a.op(ADD);
        a.dup(length,32);
        a.push_word(4);
        a.op(ADD);
        a.push_length(length);
        if let Some(sig) = selector { a.push(sig); }
        a.push_word(32);
        a.dup(count,32);
        let nonempty = a.label();
        a.dup(count,1);
        a.branch_top(nonempty);
        a.pair(out,header+4,op);
        a.mark(nonempty);
        a.uniform_offsets(offset,stop,width);
        let row = a.label();
        a.mark(row);
        layout.emit(self,&scope,0)?;
        a.dup(cursor,32);
        a.push_word(1);
        a.op(ADD);
        a.pair(cursor,32,SWAP);
        a.dup(count,32);
        a.op(LT);
        a.branch_top(row);
        a.push(&out.to_be_bytes());
        a.dup(total,4);
        a.op(op);
        Ok(true)
    }

    fn select_output(&self, plan: &SelectedTails<'_>, choice: &OutputChoice<'_>) -> Result<Label> {
        let a = &self.a;
        let scope = Scope::default();
        let gate = &choice.gate;
        let lane = plan.lanes.iter().find(|(id, _)| *id == plan.count).unwrap().1;
        let regs = std::array::from_fn(|_| a.reg());
        let base = a.reg_group(plan.lanes.len() as u32);
        let raw = a.peak();
        let fallback = a.label();
        let encoded = a.label();
        let native = a.label();
        let live = a.label();
        let mut blank = Vec::new();
        if let Some(sig) = plan.selector { blank.extend(sig); }
        blank.extend(word(32));
        blank.extend(word(0));
        let same_empty = gate.op == plan.op && gate.fallback == blank;
        if let Some((source, bits)) = operands(gate.input, Token::Shr)
            && matches!(source.value, Expr::Call { target: Target::Builtin(Builtin::CallValue), .. })
            && let Some(shift) = small(bits).filter(|&n| n <= 224)
        {
            let threshold = |word: u32, target| {
                let bytes = (num_bigint::BigUint::from(word) << shift).to_bytes_be();
                a.push_parts(&[0;32][bytes.len()..], &bytes);
                a.op(LT);
                a.branch_top(target);
            };
            let tag = small(&choice.native).unwrap();
            a.op(CALLVALUE);
            if same_empty && lane == 31 && shift >= 8 {
                let nonempty = a.label();
                let check = a.label();
                a.branch_top(nonempty);
                a.push(&[0]);
                threshold(tag, fallback);
                a.jump(check);
                a.mark(nonempty);
                a.push(&[0]);
                threshold(1, fallback);
                a.op(CALLVALUE);
                threshold(tag, encoded);
                a.mark(check);
            } else {
                threshold(1, fallback);
                a.op(CALLVALUE);
                threshold(tag, encoded);
            }
        } else {
            self.stack(&scope, gate.input, 32, 0)?;
            a.push_word(0);
            a.op(EQ);
            a.branch_top(fallback);
        }
        self.stack(&scope, gate.input, 32, 0)?;
        self.stack(&scope, &choice.native, 32, 32)?;
        a.op(EQ);
        a.branch_top(native);
        a.mark(encoded);
        a.op(CALLVALUE);
        a.pair(raw + lane, 1, DUP);
        a.branch_top(live);
        a.pair(raw, 32, POP);
        if same_empty {
            a.jump(fallback);
        } else {
            self.stack(&scope, gate.input, 32, 0)?;
            self.stack(&scope, &choice.encoded, 32, 32)?;
            a.op(EQ);
            let empty = a.label();
            a.branch_top(empty);
            a.jump(fallback);
            a.mark(empty);
            a.push_parts(&(blank.len() as u32).to_le_bytes(), &blank);
            a.pair(raw, blank.len() as u32 + 4, plan.op);
        }
        a.mark(native);
        self.native_rows(plan, base, regs, choice.native_op)?;
        a.mark(fallback);
        let len = u32::try_from(gate.fallback.len())?;
        a.push_parts(&len.to_le_bytes(), gate.fallback);
        a.pair(raw, len.checked_add(4).context("output too large")?, gate.op);
        a.mark(live);
        Ok(fallback)
    }

    fn native_rows(&self, plan: &SelectedTails<'_>, base: Reg, regs: [Reg; 6], op: u8) -> Result<()> {
        let a = &self.a;
        let [index, data, width, output, size, total] = regs;
        let mut scope = Scope::default();
        a.op(CALLVALUE);
        a.store(LINK);
        for (pos, &(id, lane)) in plan.lanes.iter().enumerate() {
            let reg = base + 32 * pos as u32;
            a.pair(LINK + lane, 1, DUP);
            a.pair(reg + 31, 1, SWAP);
            a.pop_top(1);
            scope.vars.insert(id, reg);
        }
        let count = scope.vars[&plan.count];
        scope.vars.insert(plan.index, index);
        a.push_word(1);
        a.store(index);
        let start = scope.vars[&plan.start];
        a.dup(HP, 32);
        a.dup(start, 32);
        a.op(ADD);
        a.store(data);
        let fixed = 4 + plan.fields.iter().filter_map(|field| values::width(&field.ty)).sum::<u32>();
        a.push(plan.data);
        a.bump(plan.data.len() as u32);
        a.set(output, HP);
        a.push_prefix(count);
        a.bump(4);
        let head = a.label();
        let done = a.label();
        a.mark(head);
        a.dup(index, 32);
        a.dup(count, 32);
        a.op(GT);
        a.branch_top(done);
        self.stack(&scope, &plan.length, 32, 0)?;
        a.store(width);
        if plan.data.len() < 255 {
            a.dup(start, 32);
            a.push_word(plan.data.len() as u32 + 1);
            a.op(LT);
            a.require_top();
        }
        a.dup(width, 32);
        a.push_word(plan.data.len() as u32);
        a.dup(start, 32);
        a.op(SUB);
        a.op(GT);
        let failed = a.label();
        a.branch_top(failed);
        a.dup(width, 32);
        a.push_word(fixed);
        a.op(ADD);
        a.store(size);
        a.dup(size, 32);
        a.push_word(4);
        a.op(ADD);
        a.store(total);
        a.push_prefix(size);
        for (pos, field) in plan.fields.iter().enumerate() {
            if pos == plan.tail {
                a.push_prefix(width);
                a.dup(data, 4);
                a.dup(width, 4);
                a.op(DUP);
            } else {
                let n = values::width(&field.ty).context("expected scalar field")?;
                self.stack(&scope, field, n, 0)?;
            }
        }
        a.advance(total);
        a.dup(index, 32);
        a.push_word(1);
        a.op(ADD);
        a.store(index);
        a.jump(head);
        a.mark(failed);
        a.pair(0, 0, REVERT);
        a.mark(done);
        a.dup(HP, 32);
        a.dup(output, 32);
        a.op(SUB);
        a.store(total);
        a.dup(output, 4);
        a.dup(total, 4);
        a.op(op);
        Ok(())
    }

    fn emit_tails(&self, plan: &SelectedTails<'_>, guard: Option<(&Value, &Value, Label)>) -> Result<()> {
        let a = &self.a;
        let raw = a.peak();
        let select = |top: Option<u32>, end: Reg| -> Result<()> {
            let Some((selector,encoded,fallback)) = guard else { return Ok(()) };
            let selected = a.label();
            let scope = Scope::default();
            self.stack(&scope,selector,32,0)?;
            self.stack(&scope,encoded,32,32)?;
            a.op(EQ);
            a.branch_top(selected);
            if let Some(top) = top {
                a.pair(raw,top-raw,POP);
            } else {
                a.dup(end,32);
                a.push_word(raw-32);
                a.op(SUB);
                a.pair(SCRATCH,32,SWAP);
                a.push(&raw.to_be_bytes());
                a.dup(SCRATCH,4);
                a.op(POP);
            }
            a.jump(fallback);
            a.mark(selected);
            Ok(())
        };
        let mut scope = Scope::default();
        let header = if plan.selector.is_some() { 68u32 } else { 64 };
        let count_byte = plan.lanes.iter().find(|(id,_)| *id == plan.count).unwrap().1;
        if guard.is_none() {
            a.op(CALLVALUE);
            let live = a.label();
            if matches!(plan.filter,Some((_,1))) {
                a.push_word(1);
                a.push(&[0;31]);
                a.pair(raw+count_byte,1,DUP);
                a.op(LT);
            } else {
                a.pair(raw+count_byte,1,DUP);
            }
            a.branch_top(live);
            let empty = raw+32;
            if !plan.hash { a.push(&header.to_le_bytes()); }
            plan.header(a);
            a.push_word(0);
            if let Some(call) = &plan.send {
                call.literal_call(a,empty,None,header);
            } else if plan.hash {
                a.pair(empty,header,SHA3);
                a.pair(empty+header,32,plan.op);
            } else {
                a.pair(empty,header+4,plan.op);
            }
            a.mark(live);
        }
        let data = raw + 32;
        a.push(plan.data);
        let mut top = data + plan.data.len() as u32;
        for &(id,lane) in &plan.lanes {
            a.push(&[0;31]);
            a.pair(raw+lane,1,DUP);
            scope.vars.insert(id,top);
            top += 32;
        }
        let count = scope.vars[&plan.count];
        let start = scope.vars[&plan.start];
        if plan.data.len() < 255 {
            a.dup(start,32);
            a.push_word(plan.data.len() as u32+1);
            a.op(LT);
            a.require_top();
        }
        a.dup(start,32);
        a.push_word(data);
        a.op(ADD);
        let ptr = top;
        a.push_word(plan.data.len() as u32+1);
        a.dup(start,32);
        a.op(SUB);
        let limit = top+32;
        top += 64;
        if plan.filter.is_none() && plan.send.is_none() && plan.override_field.is_none() {
            let many = a.label();
            a.push_word(1);
            a.dup(count,32);
            a.op(LT);
            a.branch_top(many);
            scope.vars.insert(plan.index,count);
            if let Some((width, trim)) = plan.modular_width() {
                a.dup(scope.vars[&width],32);
                a.dup(scope.vars[&trim],32);
                a.dup(scope.vars[&width],32);
                a.push_word(1);
                a.op(ADD);
                a.op(MOD);
                a.op(SUB);
            } else {
                self.stack(&scope,&plan.length,32,0)?;
            }
            let len = top;
            a.dup(len,32);
            a.dup(limit,32);
            a.op(LT);
            a.require_top();
            select(Some(len+32),0)?;
            if plan.modular_width().is_some() && !plan.hash {
                let nonzero = a.label();
                a.dup(len,1);
                a.branch_top(nonzero);
                let frame = header + 64 + plan.width();
                a.push(&frame.to_le_bytes());
                plan.header(a);
                a.push_word(1);
                a.push_word(32);
                for (i,field) in plan.fields.iter().enumerate() {
                    if i == plan.tail { a.push_word(plan.width()); }
                    else { self.stack(&scope,field,32,i as u32*32)?; }
                }
                a.push_word(0);
                a.pair(len+32,frame+4,plan.op);
                a.mark(nonzero);
            }
            a.push_word(0);
            a.dup(len,32);
            a.op(SUB);
            a.push_word(31);
            a.op(AND);
            let pad = len+32;
            a.dup(len,32);
            a.dup(pad,32);
            a.op(ADD);
            a.push_word(header + 64 + plan.width());
            a.op(ADD);
            let length = pad+32;
            a.dup(length,32);
            a.push_word(4);
            a.op(ADD);
            let total = length+32;
            let out = total+32;
            if plan.hash { a.push(&[0;4]); } else { a.push_length(length); }
            plan.header(a);
            a.push_word(1);
            a.push_word(32);
            self.single_tail_row(&scope,&plan,ptr,len,pad)?;
            if plan.hash {
                a.push(&(out+4).to_be_bytes());
                a.dup(length,4);
                a.op(SHA3);
                a.pair(SCRATCH,32,SWAP);
                a.pair(SCRATCH,32,plan.op);
            } else {
                a.push(&out.to_be_bytes());
                a.dup(total,4);
                a.op(plan.op);
            }
            a.mark(many);
        }
        let selected = if let Some((period,residue)) = plan.filter {
            a.dup(count,32);
            if residue == 1 {
                a.push_word(period-1);
                a.op(MUL);
                a.push_word(period);
                a.op(DIV);
            } else {
                a.dup(count,32);
                if residue != 0 { a.push_word(period-residue); a.op(ADD); }
                a.push_word(period);
                a.op(DIV);
                a.op(SUB);
            }
            top += 32;
            top-32
        } else { count };
        if self.compact_tails(plan,&mut scope,top,selected,ptr,limit,header,guard)? { return Ok(()); }
        let index = top;
        scope.vars.insert(plan.index,index);
        let len = index+32;
        let pad = len+32;
        let cursor = pad+32;
        let size = cursor+32;
        let end = size+32;
        let out = end+32;
        let base = out + 4 + header;
        a.push_word(if matches!(plan.filter,Some((_,1))) { 2 } else { 1 });
        a.push(&[0;64]);
        a.push_word(base);
        a.dup(selected,32);
        a.push_word(32);
        a.op(MUL);
        a.dup(size,32);
        a.push_word(base);
        a.op(ADD);
        a.push(&[0;4]);
        plan.header(a);
        a.dup(selected,32);
        let small = a.label();
        let ready = a.label();
        a.dup(end,32);
        a.push_word(base*2+1);
        a.op(LT);
        a.branch_top(small);
        let fill = a.label();
        a.mark(fill);
        a.dup(len,32);
        a.push_word(1);
        a.op(ADD);
        a.pair(len,32,SWAP);
        a.dup(len,32);
        a.dup(selected,32);
        a.op(LT);
        a.branch_top(fill);
        a.push_word(0);
        a.pair(len,32,SWAP);
        a.dup(end,4);
        a.push(&32u32.to_be_bytes());
        a.op(POP);
        a.jump(ready);
        a.mark(small);
        a.push(&0u32.to_be_bytes());
        a.dup(size,4);
        a.op(DUP);
        a.jump(ready);
        let head = a.label();
        let skip = a.label();
        a.mark(head);
        a.dup(index,32);
        a.push_word(1);
        a.op(ADD);
        a.pair(index,32,SWAP);
        let drop_word = || {
            a.dup(end,4);
            a.push(&32u32.to_be_bytes());
            a.op(POP);
        };
        drop_word();
        if let Some((period,residue)) = plan.filter {
            a.dup(index,32);
            a.push_word(period);
            a.op(MOD);
            a.push_word(residue);
            a.op(EQ);
            a.branch_top(skip);
        }
        a.mark(ready);
        self.stack(&scope,&plan.length,32,0)?;
        a.pair(len,32,SWAP);
        drop_word();
        a.dup(len,32);
        a.dup(limit,32);
        a.op(LT);
        a.require_top();
        a.push_word(0);
        a.dup(len,32);
        a.op(SUB);
        a.push_word(31);
        a.op(AND);
        a.pair(pad,32,SWAP);
        drop_word();
        a.dup(end,32);
        a.push_word(base);
        a.op(SUB);
        a.dup(cursor,4);
        a.push(&32u32.to_be_bytes());
        a.op(SWAP);
        a.dup(cursor,32);
        a.push_word(32);
        a.op(ADD);
        a.pair(cursor,32,SWAP);
        a.dup(end,4);
        a.push(&64u32.to_be_bytes());
        a.op(POP);
        self.single_tail_row(&scope,&plan,ptr,len,pad)?;
        a.dup(end,32);
        a.dup(len,32);
        a.op(ADD);
        a.dup(pad,32);
        a.op(ADD);
        a.push_word(plan.width()+32);
        a.op(ADD);
        a.pair(end,32,SWAP);
        drop_word();
        a.mark(skip);
        a.dup(index,32);
        a.dup(count,32);
        a.op(LT);
        a.branch_top(head);
        select(None,end)?;
        a.dup(end,32);
        a.push_word(out+4);
        a.op(SUB);
        a.pair(SCRATCH,32,SWAP);
        plan.finish(a,out+4,SCRATCH);
        if plan.hash {
            a.pair(SCRATCH,32,SWAP);
            a.pair(SCRATCH,32,plan.op);
        } else {
            a.dup(end,32);
            a.push_word(out);
            a.op(SUB);
            a.pair(SCRATCH,32,SWAP);
            a.push(&out.to_be_bytes());
            a.dup(SCRATCH,4);
            a.op(plan.op);
        }
        Ok(())
    }

    fn uniform_selection(&self, plan: &SelectedTails<'_>, scope: &mut Scope, top: Reg, selected: Reg,
                         ptr: Reg, limit: Reg, width: Reg, header: u32, steps: &[u32]) -> Result<()> {
        let a = &self.a;
        let count = scope.vars[&plan.count];
        let stop = top;
        let index = stop+32;
        let pad = index+32;
        let stride = pad+32;
        let cursor = stride+32;
        let end = cursor+32;
        let len = end+32;
        let total = len+32;
        let out = total+32;
        scope.vars.insert(plan.index,index);
        a.dup(width,32);
        a.dup(limit,32);
        a.op(LT);
        a.require_top();
        a.dup(count,32);
        a.push_word(1);
        a.op(SUB);
        a.push_word(2);
        a.push_word(0);
        a.dup(width,32);
        a.op(SUB);
        a.push_word(31);
        a.op(AND);
        a.dup(width,32);
        a.dup(pad,32);
        a.op(ADD);
        a.push_word(plan.width()+32);
        a.op(ADD);
        a.dup(selected,32);
        a.push_word(32);
        a.op(MUL);
        a.dup(selected,32);
        a.dup(stride,32);
        a.op(MUL);
        a.dup(cursor,32);
        a.op(ADD);
        a.dup(end,32);
        a.push_word(header);
        a.op(ADD);
        a.dup(len,32);
        a.push_word(4);
        a.op(ADD);
        a.push_length(len);
        plan.header(a);
        a.dup(selected,32);
        let offsets = a.label();
        a.mark(offsets);
        a.pair(stride,64,DUP);
        a.op(ADD);
        a.pair(cursor,32,SWAP);
        a.pair(cursor,64,DUP);
        a.op(LT);
        a.branch_top(offsets);
        let rows = a.label();
        let done = a.label();
        a.mark(rows);
        for (i,_) in steps.iter().enumerate() {
            self.single_tail_row(scope,plan,ptr,width,pad)?;
            let step = steps[(i+1)%steps.len()];
            a.dup(index,32);
            a.push_word(step);
            a.op(ADD);
            a.pair(index,32,SWAP);
            a.dup(if step == 1 { count } else { stop },32);
            a.op(LT);
            if i+1 == steps.len() { a.branch_top(rows); }
            else {
                let next = a.label();
                a.branch_top(next);
                a.jump(done);
                a.mark(next);
            }
        }
        a.mark(done);
        a.push(&out.to_be_bytes());
        a.dup(total,4);
        a.op(plan.op);
        Ok(())
    }

    fn compact_tails(&self, plan: &SelectedTails<'_>, scope: &mut Scope, top: u32, selected: Reg,
                     ptr: Reg, limit: Reg, header: u32, guard: Option<(&Value, &Value, Label)>) -> Result<bool> {
        let Some((width, trim)) = plan.modular_width() else { return Ok(false) };
        let increments = match plan.filter {
            None => vec![1],
            Some((period,1)) if period <= 4 => {
                let mut steps = vec![1; period as usize-1];
                steps[0] = 2;
                steps
            }
            _ => return Ok(false),
        };
        let a = &self.a;
        let divisor = top;
        let size = divisor+32;
        let operands = size+32;
        let state = operands+92;
        let index = state-28;
        let out = state+32;
        let base = out+4+header;
        let remaining = state+28;
        let max = u32::MAX;
        let offset = 0x00ff_ffff;
        let width = scope.vars[&width];
        let trim = scope.vars[&trim];
        if plan.filter.is_some() && !plan.hash {
            let variable = a.label();
            a.dup(trim,1);
            a.branch_top(variable);
            self.uniform_selection(plan,scope,top,selected,ptr,limit,width,header,&increments)?;
            a.mark(variable);
        }
        scope.vars.insert(plan.index,index);
        a.dup(width,32);
        a.push_word(1);
        a.op(ADD);
        a.dup(selected,32);
        a.push_word(32);
        a.op(MUL);
        if trim == width+32 { a.pair(width,64,DUP); }
        else { a.dup(width,32); a.dup(trim,32); }
        a.push(&[0;36]);
        a.dup(ptr,4);
        a.push(&[0;12]);
        a.push(&(base-32).to_be_bytes());
        a.dup(selected,1);
        a.dup(size,3);
        a.push(&[0;4]);
        plan.header(a);
        a.dup(selected,32);
        let head = a.label();
        let done = a.label();
        a.dup(size,32);
        a.push_word(base);
        a.op(GT);
        let large = a.label();
        a.branch_top(large);
        a.push(&0u32.to_be_bytes());
        a.dup(size,4);
        a.op(DUP);
        a.jump(head);
        a.mark(large);
        let fill = a.label();
        a.mark(fill);
        a.dup(index,32);
        a.push_word(1);
        a.op(ADD);
        a.pair(index,32,SWAP);
        a.dup(index,32);
        a.dup(selected,32);
        a.op(LT);
        a.branch_top(fill);
        a.push_word(0);
        a.pair(index,32,SWAP);
        a.push_word(base);
        a.dup(size,32);
        a.op(ADD);
        a.pair(SCRATCH,32,SWAP);
        a.dup(SCRATCH,4);
        a.push(&64u32.to_be_bytes());
        a.op(POP);
        a.mark(head);
        for (i, &step) in increments.iter().enumerate() {
            a.pair(operands,96,DUP);
            a.push_word(step);
            a.op(ADD);
            a.dup(divisor,32);
            a.op(MULMOD);
            a.op(SUB);
            a.push(&lanes([0,1,0,0,max,max,0,1]));
            a.op(MUL);
            a.dup(state,32);
            a.push(&lanes([max,0,max,0,0,0,max,max]));
            a.op(AND);
            a.push(&lanes([step,0,0,0,LINK,256,31,0xff00_0000 + plan.width()+63]));
            a.op(ADD);
            a.op(ADD);
            a.push(&lanes([max,max,max,max,max,31,max,max-31]));
            a.op(AND);
            a.pair(state,32,SWAP);
            a.push_word(offset);
            a.op(AND);
            a.pair(state+24,4,DUP);
            a.push(&32u32.to_be_bytes());
            a.op(SWAP);
            a.push_word(0);
            a.op(AND);
            a.push(&[0;28]);
            a.pair(state+4,4,DUP);
            a.op(OR);
            a.dup(limit,32);
            a.op(LT);
            a.require_top();
            for (j, field) in plan.fields.iter().enumerate() {
                if j == plan.tail { a.push_word(plan.width()); }
                else if let Some((k,condition,replacement)) = &plan.override_field && *k == j {
                    let replace = a.label();
                    let next = a.label();
                    self.stack(scope,condition,1,32*j as u32)?;
                    a.branch_top(replace);
                    self.stack(scope,field,32,32*j as u32)?;
                    a.jump(next);
                    a.mark(replace);
                    self.stack(scope,replacement,32,32*j as u32)?;
                    a.mark(next);
                } else { self.stack(scope,field,32,32*j as u32)?; }
            }
            a.push(&[0;28]);
            a.pair(state+4,12,DUP);
            a.op(DUP);
            a.pair(state+16,8,DUP);
            a.op(DUP);
            a.pair(remaining,1,DUP);
            if i+1 == increments.len() { a.branch_top(head); }
            else {
                let next = a.label();
                a.branch_top(next);
                a.jump(done);
                a.mark(next);
            }
        }
        a.mark(done);
        a.push(&[0;29]);
        a.dup(state,3);
        a.push_word(header);
        a.op(ADD);
        a.pair(SCRATCH,32,SWAP);
        if let Some((selector, encoded, fallback)) = guard {
            let yes = a.label();
            self.stack(scope,selector,32,0)?;
            self.stack(scope,encoded,32,32)?;
            a.op(EQ);
            a.branch_top(yes);
            a.dup(SCRATCH,32);
            a.push_word(out+68-a.peak());
            a.op(ADD);
            a.pair(SCRATCH,32,SWAP);
            a.push(&a.peak().to_be_bytes());
            a.dup(SCRATCH,4);
            a.op(POP);
            a.jump(fallback);
            a.mark(yes);
        }
        if let Some(call) = &plan.send {
            a.dup(SCRATCH,32);
            a.push_word(out+4);
            a.op(ADD);
            a.pair(LINK,32,SWAP);
            a.dup(LINK,4);
            a.push(&64u32.to_be_bytes());
            a.op(POP);
            call.literal_call(a,out,Some(SCRATCH),0);
            return Ok(true);
        }
        if plan.hash {
            plan.finish(a,out+4,SCRATCH);
            a.pair(SCRATCH,32,SWAP);
            a.pair(SCRATCH,32,plan.op);
        } else {
            for i in (1..4).rev() { a.pair(SCRATCH+28+i,1,DUP); }
            a.push(&[0]);
            a.pair(out,4,SWAP);
            a.dup(SCRATCH,32);
            a.push_word(4);
            a.op(ADD);
            a.pair(SCRATCH,32,SWAP);
            a.push(&out.to_be_bytes());
            a.dup(SCRATCH,4);
            a.op(plan.op);
        }
        Ok(true)
    }

    fn single_tail_row(&self, scope: &Scope, plan: &SelectedTails<'_>, ptr: Reg, len: Reg, pad: Reg) -> Result<()> {
        for (i,field) in plan.fields.iter().enumerate() {
            if i == plan.tail { self.a.push_word(plan.width()); }
            else { self.stack(scope,field,32,32*i as u32)?; }
        }
        self.a.emit_record_tail(ptr,len,pad);
        Ok(())
    }

    pub(in crate::codegen) fn empty_packed_batch(&self, scope: &Scope, body: &[Stmt]) -> Option<Local> {
        let at = body.iter().position(|s| matches!(s, Stmt::While(_)))?;
        let (prefix, tail) = body.split_at(at);
        let [Stmt::While(inner), rest @ ..] = tail else { return None };
        let RecordLoop { at, id, fields, steps } = RecordLoop::parse(scope, prefix, inner)?;
        if at == 0 { return None; }
        let count = batch_count(prefix, &steps)?;
        let plan = VariableRecord::parse(fields, rest, id)?;
        if !plan.multiple || plan.guard.is_some() || plan.native.is_some() { return None; }
        let Destination::Exit(op) = plan.destination else { return None };
        let pure = std::collections::HashSet::new();
        let mut source = None;
        for stmt in prefix.iter().rev() {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if !analysis::discardable(value, &pure) { return None; }
            if *binding == count {
                source = Some(value.clone());
            } else if let Some(expr) = &mut source
                && matches!(value.value, Expr::Local(_) | Expr::Call { target: Target::Builtin(Builtin::CallValue), .. })
            {
                substitute(expr, &[(*binding, value.clone())]);
            }
        }
        let lane = input_byte(&source?)?;
        let a = &self.a;
        let live = a.label();
        a.op(CALLVALUE);
        a.store(SCRATCH);
        a.pair(SCRATCH + lane, 1, DUP);
        a.branch_top(live);
        let header = if plan.selector.is_some() { 68u32 } else { 64u32 };
        a.push(&header.to_le_bytes());
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push_word(32);
        a.push_word(0);
        a.dup(HP, 4);
        a.push(&(header + 4).to_be_bytes());
        a.op(op);
        a.mark(live);
        Some(count)
    }

    pub(in crate::codegen) fn pack_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block, rest: &[Stmt]) -> Result<bool> {
        let normalized = filtered_append(body);
        let body = normalized.as_ref().unwrap_or(body);
        let Some(RecordLoop { at, id, fields, steps }) = RecordLoop::parse(scope, prefix, body) else {
            return Ok(false);
        };
        let exact_count = if at > 0 { batch_count(prefix, &steps) } else { None };
        if exact_count.is_some() && !analysis::escapes(rest, &[id])
            && fields.iter().all(|field| expressions::stackable(field) || slice_args(field).is_some())
        {
            self.check_unused_rows(scope, &steps, at, fields)?;
            self.block(scope, &rest.to_vec())?;
            return Ok(true);
        }
        if let Some(count) = exact_count
            && let Some(plan) = VariableRecord::snapshots(fields, rest, id)
        {
            self.variable_batch(scope, prefix, steps, at, plan, Some(count))?;
            return Ok(true);
        }
        if let Some(plan) = VariableRecord::parse(fields, rest, id) {
            let count = exact_count.filter(|_| plan.guard.is_none());
            if plan.nested && count.is_none() { return Ok(false); }
            if plan.multiple && plan.native.is_some() { return Ok(false); }
            if let Some(count) = count
                && self.consecutive_slices(scope, prefix, &steps, at, &plan, count)
            {
                return Ok(true);
            }
            self.variable_batch(scope, prefix, steps, at, plan, count)?;
            return Ok(true);
        }
        let mut tail = rest.to_vec();
        let Some((elem, selector)) = consumer(&mut tail, id) else { return Ok(false) };
        let Slot::Tuple(slots) = &elem else { return Ok(false) };
        if let Some(plan) = VariableRecord::from_fields(fields, slots, selector, Destination::Bytes(id, &tail)) {
            if plan.nested && exact_count.is_none() { return Ok(false); }
            self.variable_batch(scope, prefix, steps, at, plan, exact_count)?;
            return Ok(true);
        }
        let mut resolved = fields.to_vec();
        for field in &mut resolved { resolve(field, &HashMap::new()); }
        let mut plan = Layout { data: Vec::new(), words: Vec::new() };
        if plan.fields(slots, &resolved, &[]).is_none() || !plan.words.windows(2).all(|w| w[0].0 < w[1].0) {
            return Ok(false);
        }
        if elem.dynamic()
            && let Some(Stmt::TupleDecl { value: Value { value: Expr::Call {
                target: Target::Builtin(Builtin::Call), args, .. }, .. }, .. }) = tail.first()
            && analysis::local(&args[2]) == Some(id)
            && self.stream_batch(scope, prefix, body, &tail, &plan, selector)?
        {
            return Ok(true);
        }
        let mark = self.a.checkpoint();
        let width = plan.len()?;
        let (start, count) = self.pack_records(scope, steps, at, plan, width)?;
        let ptr = self.a.pack_payload(start, count, width, elem.dynamic(), selector);
        self.consume_packed(scope, mark, ptr, id, &tail)?;
        Ok(true)
    }

    fn check_unused_rows(&self, scope: &Scope, steps: &[Stmt], at: usize, fields: &[Value]) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        let head = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((head, end));
        a.mark(head);
        for stmt in &steps[..at] { self.statement(&mut inner, stmt)?; }
        for field in fields {
            if analysis::discardable(field, &Default::default()) { continue; }
            if let Some((source, from, len, checked)) = slice_args(field) {
                let start = self.slice_operand(&inner, from)?;
                let size = self.slice_operand(&inner, len)?;
                if checked { a.check_slice(inner.vars[&source], Some(start), size); }
            } else {
                self.expr(&inner, field)?;
            }
        }
        for stmt in &steps[at..] { self.statement(&mut inner, stmt)?; }
        a.jump(head);
        a.mark(end);
        a.release(mark, &[]);
        Ok(())
    }

    fn pack_records(
        &self, scope: &Scope, mut steps: Block, at: usize, plan: Layout<'_>, width: u32,
    ) -> Result<(Reg, Reg)> {
        let a = &self.a;
        let start = a.copy(HP);
        let count = a.num(0);
        let head = a.label();
        let end = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((head, end));
        a.mark(head);
        for stmt in &steps[..at] {
            if !self.projected_statement(&mut inner, stmt)? {
                self.statement(&mut inner, stmt)?;
            }
        }
        plan.emit(self, &inner, 0)?;
        a.bump(width);
        a.dup(count, 32);
        a.push_word(1);
        a.op(ADD);
        a.store(count);
        self.block(&inner, &steps.split_off(at))?;
        a.jump(head);
        a.mark(end);
        Ok((start, count))
    }
}

impl Asm {
    fn pack_payload(
        &self, start: Reg, count: Reg, width: u32, dynamic: bool, selector: Option<[u8; 4]>,
    ) -> Reg {
        let data_size = self.bin(HP, SUB, start);
        let ptr = self.copy(HP);
        let header = if selector.is_some() { 68 } else { 64 };
        let offsets = dynamic.then(|| self.scale(count, true));
        let payload = offsets.map_or(data_size, |n| self.bin(data_size, ADD, n));
        self.dup(payload, 32);
        self.push_word(header);
        self.op(ADD);
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.dup(count, 32);
        self.bump(32 + header);
        if let Some(offset) = offsets {
            self.pack_offsets(offset, data_size, width);
        }
        self.append_mem(start, data_size);
        ptr
    }

    fn pack_offsets(&self, offset: Reg, data_size: Reg, width: u32) {
        let stop = self.bin(offset, ADD, data_size);
        let next = self.label();
        let done = self.label();
        self.mark(next);
        self.dup(offset, 32);
        self.dup(stop, 32);
        self.op(EQ);
        self.branch_top(done);
        self.append(offset, 32);
        self.dup(offset, 32);
        self.push_word(width);
        self.op(ADD);
        self.store(offset);
        self.jump(next);
        self.mark(done);
    }
}

enum Destination<'a> {
    Exit(u8),
    Bytes(Local, &'a Block),
}

struct RecordEdit<'a> {
    index: &'a Value,
    offset: u32,
    replacement: &'a Value,
    guard: Option<&'a Value>,
    following: Option<Vec<u32>>,
}

struct VariableRecord<'a> {
    fields: &'a [Value],
    bytes: usize,
    multiple: bool,
    nested: bool,
    source: Local,
    from: &'a Value,
    len: &'a Value,
    checked: bool,
    selector: Option<[u8; 4]>,
    destination: Destination<'a>,
    edit: Option<RecordEdit<'a>>,
    guard: Option<&'a Value>,
    native: Option<(&'a Value, u8)>,
    native_first: bool,
    rest: &'a [Stmt],
}

fn slice_args(field: &Value) -> Option<(Local, &Value, &Value, bool)> {
    let Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } = &field.value
        else { return None };
    let [base, from, len] = args.as_slice() else { return None };
    if base.ty != Ty::Bytes || !expressions::stackable(from) || !expressions::stackable(len) {
        return None;
    }
    Some((analysis::local(base)?, from, len, !matches!(checks, Checks::Proven)))
}

fn exit(stmt: &Stmt) -> Option<(&Value, u8)> {
    match stmt {
        Stmt::Halt(Some(value)) => Some((value, RETURN)),
        Stmt::Revert(Some(value)) => Some((value, REVERT)),
        _ => None,
    }
}

impl<'a> VariableRecord<'a> {
    fn snapshots(fields: &'a [Value], rest: &'a [Stmt], id: Local) -> Option<Self> {
        let [Stmt::Decl { binding, value: before }, change, last] = rest
            else { return None };
        let independent = |v: &Value| !references(v, id) && !references(v, *binding);
        let (guard, change) = match change {
            Stmt::If { condition, then_body, else_branch: None } => {
                if !independent(condition) || !expressions::stackable(condition) { return None; }
                let [write] = then_body.as_slice() else { return None };
                (Some(condition), write)
            }
            write => (None, write),
        };
        let Stmt::Assign { target, value } = change else { return None };
        let (output, op) = exit(last)?;
        let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &output.value
            else { return None };
        let [old, after] = args.as_slice() else { return None };
        if analysis::local(old) != Some(*binding) { return None; }
        let Expr::Call { target: Target::Encode { slots, selector }, args, .. } = &before.value
            else { return None };
        let Expr::Call { target: Target::Encode { slots: next, selector: sig }, args: inputs, .. } =
            &after.value else { return None };
        if slots != next || selector != sig || analysis::local(&args[0]) != Some(id)
            || analysis::local(&inputs[0]) != Some(id) { return None; }
        let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
        let Slot::Tuple(slots) = elem.as_ref() else { return None };
        let Expr::Field { base, index: field } = &target.value else { return None };
        let Expr::Index { base, index, .. } = &base.value else { return None };
        if analysis::local(base) != Some(id) { return None; }
        if !independent(index) || !expressions::stackable(index) || !independent(value) { return None; }
        let following = match slots.get(*field)? {
            Slot::Uint(256) | Slot::Int(256) | Slot::Address | Slot::Bool
                if expressions::stackable(value) => None,
            Slot::Uint(bits) if expressions::stackable(value) && fits_unsigned(value, *bits) => None,
            Slot::Bytes | Slot::String if value.ty == Ty::Bytes
                && matches!(value.value, Expr::Constant(_) | Expr::Local(_)) =>
                Some(slots.iter().enumerate().skip(*field + 1)
                    .filter(|(_, slot)| slot.dynamic())
                    .map(|(i, _)| u32::try_from(i).ok()?.checked_mul(32))
                    .collect::<Option<Vec<_>>>()?),
            _ => return None,
        };
        let mut plan = Self::from_fields(fields, slots, *selector, Destination::Exit(op))?;
        let offset = u32::try_from(*field).ok()?.checked_mul(32)?;
        plan.edit = Some(RecordEdit { index, offset, replacement: value, guard, following });
        Some(plan)
    }

    fn parse(fields: &'a [Value], rest: &'a [Stmt], id: Local) -> Option<Self> {
        let (first, mut rest) = rest.split_first()?;
        let mut guard = None;
        let mut native = None;
        let mut native_first = false;
        let (value, op) = if let Stmt::If { condition, then_body, else_branch: None } = first {
            if references(condition, id) || !expressions::stackable(condition) { return None; }
            guard = Some(condition);
            let [stmt] = then_body.as_slice() else { return None };
            let mut selected = exit(stmt)?;
            if let [Stmt::If { condition: next, then_body, else_branch: None }, after @ ..] = rest
                && let [other] = then_body.as_slice()
                && let Some((array, opcode)) = exit(other)
                && expressions::stackable(next) && !references(next, id)
            {
                if analysis::local(selected.0) == Some(id) {
                    native = Some((condition, selected.1));
                    native_first = true;
                    guard = Some(next);
                    selected = (array, opcode);
                    rest = after;
                } else if analysis::local(array) == Some(id) {
                    native = Some((next, opcode));
                    rest = after;
                }
            }
            selected
        } else if let Stmt::Decl { binding, value } = first {
            let (result, op) = exit(rest.first()?)?;
            if analysis::local(result) != Some(*binding) { return None; }
            (value, op)
        } else {
            exit(first)?
        };
        if analysis::escapes(rest, &[id]) { return None; }
        let Expr::Call { target: Target::Encode { slots, selector }, args, .. } = &value.value else { return None };
        let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
        let Slot::Tuple(slots) = elem.as_ref() else { return None };
        if analysis::local(&args[0]) != Some(id) { return None; }
        let mut plan = Self::from_fields(fields, slots, *selector, Destination::Exit(op))?;
        plan.guard = guard;
        plan.native = native;
        plan.native_first = native_first;
        plan.rest = rest;
        Some(plan)
    }

    fn from_fields(fields: &'a [Value], slots: &[Slot], selector: Option<[u8; 4]>,
                   destination: Destination<'a>) -> Option<Self> {
        if slots.len() != fields.len() { return None; }
        let mut tail = None;
        let mut multiple = false;
        let mut nested = false;
        for (i, (slot, field)) in slots.iter().zip(fields).enumerate() {
            match slot {
                Slot::Bytes | Slot::String => {
                    multiple |= tail.replace((i, slice_args(field)?)).is_some();
                }
                Slot::Tuple(parts) if slot.dynamic() => {
                    let Expr::Call { target: Target::Constructor, args, .. } = &field.value
                        else { return None };
                    let child = Self::from_fields(args, parts, None, Destination::Exit(RETURN))?;
                    tail = Some((i, (child.source, child.from, child.len, child.checked)));
                    multiple = true;
                    nested = true;
                }
                Slot::Uint(bits) if expressions::stackable(field) && fits_unsigned(field, *bits) => (),
                Slot::Uint(256) | Slot::Int(256) | Slot::Address | Slot::Bool
                    if expressions::stackable(field) => (),
                _ => return None,
            }
        }
        let (bytes, (source, from, len, checked)) = tail?;
        Some(Self {
            fields, bytes, multiple, nested, source, from, len, checked, selector, destination,
            guard: None, native: None, native_first: false, rest: &[], edit: None,
        })
    }
}

fn fits_unsigned(value: &Value, bits: u32) -> bool {
    let fits = |v: &Value| literal(v).is_some_and(|bytes|
        bytes.len() == 32 && bytes[..32 - bits as usize / 8].iter().all(|b| *b == 0));
    fits(value) || matches!(&value.value, Expr::Binary { op: Token::BitAnd, left, right, .. }
        if fits(left) || fits(right))
}

struct SliceFacts<'a> {
    prefix: &'a [Stmt],
    steps: &'a [Stmt],
}

impl SliceFacts<'_> {
    fn initializer(&self, id: Local) -> Option<&Value> {
        let (at, init) = self.prefix.iter().enumerate().rev().find_map(|(at, stmt)| match stmt {
            Stmt::Decl { binding, value } if *binding == id => Some((at, value)),
            _ => None,
        })?;
        let reassigned = |v: &Value, write: bool| write && references(v, id);
        if analysis::any_value(&self.prefix[at + 1..], &reassigned)
            || analysis::any_value(self.steps, &reassigned) { return None; }
        Some(init)
    }

    fn unsigned_bound(value: &Value) -> Option<u32> {
        if value.ty != Ty::Uint { return None; }
        let number32 = |v: &Value| literal(v).and_then(number).map(|n| n as u32);
        match &value.value {
            Expr::Binary { op: Token::BitAnd, left, right, .. } =>
                number32(left).or_else(|| number32(right)),
            Expr::Binary { op: Token::Percent, right, .. } => number32(right)?.checked_sub(1),
            _ => number32(value),
        }
    }

    fn indexed_start_bound(&self, start: &Value) -> Option<u32> {
        let [_, Stmt::Assign { target, .. }] = self.steps else { return None };
        let index = analysis::local(target)?;
        let Expr::Binary { op: Token::Plus, left, right, .. } = &start.value else { return None };
        let seed = if analysis::local(left) == Some(index) { right }
            else if analysis::local(right) == Some(index) { left }
            else { return None };
        let base = self.initializer(analysis::local(seed)?)?;
        let limit = self.initializer(batch_count(self.prefix, self.steps)?)?;
        Self::unsigned_bound(base)?.checked_add(Self::unsigned_bound(limit)?)
    }

    fn slice_limit(&self, source: Local, from: &Value) -> Option<u32> {
        let size = u32::try_from(literal(self.initializer(source)?)?.len()).ok()?;
        let start = analysis::local(from).and_then(|id| self.initializer(id)).unwrap_or(from);
        let bound = Self::unsigned_bound(start).or_else(|| self.indexed_start_bound(start))
            .or_else(|| self.loop_index_bound(from))?;
        if bound > size { return None; }
        size.checked_add(1)
    }

    fn loop_index_bound(&self, from: &Value) -> Option<u32> {
        let limit = batch_count(self.prefix, self.steps)?;
        let Stmt::Decl { binding: index, .. } = self.prefix.last()? else { return None };
        let id = analysis::local(from)?;
        if id != *index && !self.steps.iter().any(|stmt|
            matches!(stmt, Stmt::Decl { binding, value }
                if *binding == id && analysis::local(value) == Some(*index))) {
            return None;
        }
        self.count_bound(limit)
    }

    fn count_bound(&self, mut limit: Local) -> Option<u32> {
        for _ in 0..8 {
            let value = self.initializer(limit)?;
            if let Some(bound) = Self::unsigned_bound(value) { return Some(bound); }
            limit = analysis::local(value)?;
        }
        None
    }

    fn last_slice_bound(&self, scope: &Scope, slice: &PreparedSlice<'_>) -> Option<(Reg,u32)> {
        let [_, Stmt::Assign { .. }, rest @ ..] = self.steps else { return None };
        if !rest.iter().all(|s| matches!(s, Stmt::Decl { value, .. } if mutation::scalar(value))) {
            return None;
        }
        let size = u32::try_from(literal(self.initializer(slice.source)?)?.len()).ok()?;
        let (start, width) = if self.loop_index_bound(slice.start).is_some() {
            (0, slice.length)
        } else {
            let start = number(literal(slice.start)?)? as u32;
            let Expr::Binary { op: Token::Plus, left, right, .. } = &slice.length.value else { return None };
            let width = if self.loop_index_bound(right).is_some() { left.as_ref() }
                else if self.loop_index_bound(left).is_some() { right.as_ref() }
                else { return None };
            (start, width)
        };
        let id = analysis::local(width)?;
        Self::unsigned_bound(self.initializer(id)?)?;
        Some((*scope.vars.get(&id)?, size.checked_sub(start)?.checked_add(1)?))
    }

    fn consecutive_limit(&self, source: Local, seed: Local, len: Local, count: Local) -> Option<u32> {
        Self::unsigned_bound(self.initializer(len)?)?;
        Self::unsigned_bound(self.initializer(count)?)?;
        let start = self.initializer(seed)?;
        let shifted = matches!(&start.value, Expr::Binary { op: Token::Shr, left, right, .. }
            if left.ty == Ty::Uint && literal(right).and_then(number).is_some_and(|n| (1..=255).contains(&n)));
        if !shifted && Self::unsigned_bound(start).is_none() { return None; }
        u32::try_from(literal(self.initializer(source)?)?.len()).ok()?.checked_add(2)
    }

    fn positive_sum(&self, value: &Value) -> bool {
        let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return false };
        let positive = |v: &Value| literal(v).and_then(number).is_some_and(|n| n != 0);
        let bounded = |v: &Value| analysis::local(v).map_or(Some(v), |id| self.initializer(id))
            .is_some_and(|init| fits_unsigned(init, 32));
        value.ty == Ty::Uint && ((positive(left) && bounded(right)) || (positive(right) && bounded(left)))
    }

    fn immutable_array(&self, id: Local) -> Option<&[Value]> {
        let at = self.prefix.iter().rposition(|stmt|
            matches!(stmt, Stmt::Decl {binding, ..} if *binding == id))?;
        if analysis::escapes(&self.prefix[at + 1..], &[id])
            || batch_count(self.prefix, self.steps).is_none() { return None; }
        let Expr::Array(items) = &self.initializer(id)?.value else { return None };
        Some(items)
    }

    fn array_divisor(&self, value: &Value) -> Option<usize> {
        let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &value.value
            else { return None };
        let len = self.immutable_array(analysis::local(&args[0])?)?.len();
        (len > 0).then_some(len)
    }

    fn checked_step(&self, step: &Stmt) -> Option<Stmt> {
        let Stmt::Decl { binding, value } = step else { return None };
        let Expr::Binary { op: Token::Slash | Token::Percent, right, .. } =
            &value.value else { return None };
        let divisor = self.array_divisor(right);
        if divisor.is_none() && !self.positive_sum(right) { return None; }
        let mut value = value.clone();
        if let Expr::Binary { check_divisor, right, .. } = &mut value.value {
            *check_divisor = false;
            if let Some(len) = divisor { right.value = Expr::Constant(word(len).to_vec()); }
        }
        Some(Stmt::Decl { binding: *binding, value })
    }
}

fn batch_count(prefix: &[Stmt], steps: &[Stmt]) -> Option<Local> {
    let [Stmt::If { condition, then_body, else_branch: None }, body @ ..] = steps else { return None };
    if !matches!(then_body.as_slice(), [Stmt::Break]) { return None; }
    let Expr::Binary { op: Token::EqEq | Token::Ge, left, right, .. } = &condition.value else { return None };
    let index = analysis::local(left)?;
    let count = analysis::local(right)?;
    if left.ty != Ty::Uint || index == count { return None; }
    let Stmt::Decl { binding, value } = prefix.last()? else { return None };
    if *binding != index || literal(value).and_then(number) != Some(0) { return None; }
    let mut advanced = false;
    for (pos, stmt) in body.iter().enumerate() {
        match stmt {
            Stmt::Decl { value, .. } if expressions::stackable(value) => (),
            Stmt::Assign { target, value } if !advanced && analysis::local(target) == Some(index) => {
                let value = if let Some(next) = analysis::local(value) {
                    body[..pos].iter().find_map(|stmt| match stmt {
                        Stmt::Decl { binding, value } if *binding == next => Some(value),
                        _ => None,
                    })?
                } else { value };
                let Expr::Binary { op: Token::Plus, left, right, .. } = &value.value else { return None };
                if analysis::local(left) != Some(index) || literal(right).and_then(number) != Some(1) {
                    return None;
                }
                advanced = true;
            }
            _ => return None,
        }
    }
    advanced.then_some(count)
}

#[derive(Clone, Copy)]
struct RowOrigin {
    preceding: Option<usize>,
    fixed: u32,
}

enum RowSegment<'a> {
    Scalar(&'a Value),
    Fixed(u32),
    Offset(usize, RowOrigin),
    Payload(usize),
}

struct SpanPlan<'a> {
    source: Local,
    start: &'a Value,
    length: &'a Value,
    check: Option<u32>,
    limit: Option<(Reg, u32)>,
    pointer: Reg,
    variable: bool,
}

#[derive(Default)]
struct PackedOffsets<'a> {
    segments: Vec<RowSegment<'a>>,
    spans: Vec<SpanPlan<'a>>,
    fixed: Vec<u32>,
    header: u32,
    maximum: u32,
    zeros: Reg,
}

impl SliceFacts<'_> {
    fn span_bound(&self, v: &Value) -> Option<u32> {
        if let Some(limit) = Self::unsigned_bound(v) { return Some(limit); }
        if let Some(id) = analysis::local(v) {
            return self.loop_index_bound(v).or_else(|| Self::unsigned_bound(self.initializer(id)?));
        }
        if let Expr::Binary { op: Token::Plus, left, right, .. } = &v.value {
            return self.span_bound(left)?.checked_add(self.span_bound(right)?);
        }
        None
    }
}

impl<'a> PackedOffsets<'a> {
    fn plan(scope: &Scope, facts: &SliceFacts<'_>, fields: &'a [Value]) -> Option<Self> {
        if !facts.steps.iter().skip(1).all(|s| match s {
            Stmt::Assign { value, .. } | Stmt::Decl { value, .. } => mutation::scalar(value),
            _ => false,
        }) { return None; }
        let mut plan = Self::default();
        plan.tuple(scope, facts, fields, RowOrigin { preceding: None, fixed: 0 })?;
        plan.maximum.checked_add(plan.header)?;
        (plan.spans.len() >= 2).then_some(plan)
    }

    fn tuple(&mut self, scope: &Scope, facts: &SliceFacts<'_>, fields: &'a [Value], origin: RowOrigin) -> Option<()> {
        let width = u32::try_from(fields.len()).ok()?.checked_mul(32)?;
        self.header = self.header.checked_add(width)?;
        let first = self.spans.len();
        let mut head = Vec::new();
        let insertion = self.segments.len();
        for field in fields {
            if mutation::scalar(field) {
                head.push(RowSegment::Scalar(field));
                continue;
            }
            let lane = self.spans.len();
            let base = if lane == first {
                head.push(RowSegment::Fixed(width));
                RowOrigin { preceding: origin.preceding, fixed: origin.fixed.checked_add(width)? }
            } else {
                head.push(RowSegment::Offset(lane - 1, origin));
                RowOrigin { preceding: Some(lane - 1), fixed: 0 }
            };
            if let Expr::Call { target: Target::Constructor, args, .. } = &field.value {
                self.tuple(scope, facts, args, base)?;
                continue;
            }
            if lane >= 8 { return None; }
            let (source, start, length, checked) = slice_args(field)?;
            if !mutation::scalar(start) || !mutation::scalar(length) { return None; }
            let size = u32::try_from(literal(facts.initializer(source)?)?.len()).ok()?;
            let start_bound = facts.span_bound(start)?;
            if start_bound > size { return None; }
            let proven = facts.span_bound(length).is_some_and(|n| n <= size - start_bound);
            let limit = if checked && !proven {
                facts.last_slice_bound(scope, &PreparedSlice {
                    field: lane, source, start, length, checked, fixed: None, padding: None, lookup: None,
                })
            } else { None };
            let check = (checked && !proven && limit.is_none()).then_some(size.checked_add(1)?);
            self.maximum = self.maximum.checked_add(size.checked_add(31)?)?;
            self.header = self.header.checked_add(32)?;
            self.fixed.push(self.header);
            self.spans.push(SpanPlan { source, start, length, check, limit, pointer: 0, variable: false });
            self.segments.push(RowSegment::Payload(lane));
        }
        self.segments.splice(insertion..insertion, head);
        Some(())
    }

    fn prepare(&mut self, scope: &Scope, count: Reg, a: &Asm) {
        self.zeros = a.num(0);
        for span in &mut self.spans {
            if let Some((width, end)) = span.limit {
                a.dup(count, 32);
                a.dup(width, 32);
                a.op(ADD);
                a.push_word(end);
                a.op(LT);
                a.require_top();
            }
            let start = literal(span.start).and_then(number);
            span.variable = start.is_none();
            span.pointer = a.add(scope.vars[&span.source], 32 + start.unwrap_or(0) as u32);
        }
    }

    fn lane(reg: Reg, index: usize) -> u32 {
        reg + 28 - index as u32 * 4
    }

    fn word(a: &Asm, reg: Reg, index: usize) {
        a.push(&[0; 28]);
        a.pair(Self::lane(reg, index), 4, DUP);
    }

    fn emit(&self, g: &Generator<'_>, scope: &Scope, table: &Table) -> Result<()> {
        let a = &g.a;
        let mark = a.checkpoint();
        let total = self.spans.iter().map(|s|
            u32::from(s.variable) + u32::from(analysis::local(s.length).is_none())).sum();
        let base = a.reg_group(total);
        let mut words = 0;
        let mut spans = Vec::new();
        for span in &self.spans {
            let ptr = if span.variable {
                a.dup(span.pointer, 32);
                g.stack(scope, span.start, 32, words * 32 + 32)?;
                a.op(ADD);
                let reg = base + 32 * words;
                words += 1;
                reg
            } else { span.pointer };
            let len = if let Some(id) = analysis::local(span.length) {
                scope.vars[&id]
            } else {
                g.stack(scope, span.length, 32, words * 32)?;
                let reg = base + 32 * words;
                words += 1;
                reg
            };
            spans.push((ptr, len));
        }
        if words != 0 {
            a.pair(base, words * 32, SWAP);
            a.pop_top(words * 32);
        }
        for (span, &(_, len)) in self.spans.iter().zip(&spans) {
            if let Some(bound) = span.check {
                a.dup(len, 32);
                a.push_word(bound);
                g.stack(scope, span.start, 32, 64)?;
                a.op(SUB);
                a.op(LT);
                a.require_top();
            }
        }
        let bytes = (8 - spans.len()) * 4;
        if bytes > 0 { a.push(&[0; 32][..bytes]); }
        for &(_, len) in spans.iter().rev() { a.dup(len, 4); }
        let widths = a.take();
        a.push(&0xffffffe0u32.to_be_bytes().repeat(8));
        a.dup(widths, 32);
        a.op(SUB);
        a.push(&31u32.to_be_bytes().repeat(8));
        a.op(AND);
        let pads = a.take();
        a.dup(widths, 32);
        a.dup(pads, 32);
        a.op(ADD);
        a.push(&1u32.to_be_bytes().repeat(8));
        a.op(MUL);
        let mut fixed = [0; 32];
        for (i, position) in self.fixed.iter().enumerate() {
            fixed[28 - 4 * i..32 - 4 * i].copy_from_slice(&position.to_be_bytes());
        }
        a.push(&fixed);
        a.op(ADD);
        let ends = a.take();
        for segment in &self.segments {
            match segment {
                RowSegment::Scalar(value) => g.stack(scope, value, 32, 0)?,
                RowSegment::Fixed(width) => a.push_word(*width),
                RowSegment::Offset(lane, origin) => {
                    Self::word(a, ends, *lane);
                    if let Some(index) = origin.preceding {
                        Self::word(a, ends, index);
                        a.op(SUB);
                    }
                    if origin.fixed != 0 {
                        a.push_word(origin.fixed);
                        a.op(SUB);
                    }
                }
                RowSegment::Payload(index) => {
                    let (ptr, len) = spans[*index];
                    a.dup(len, 32);
                    a.dup(ptr, 4);
                    a.dup(len, 4);
                    a.op(DUP);
                    a.push(&self.zeros.to_be_bytes());
                    a.pair(Self::lane(pads, *index), 4, DUP);
                    a.op(DUP);
                }
            }
        }
        a.dup(HP, 32);
        Self::word(a, ends, spans.len() - 1);
        a.op(ADD);
        a.pair(HP, 32, SWAP);
        a.write_record_offset(table);
        a.release(mark, &[]);
        Ok(())
    }
}

struct Table {
    output: Reg,
    base: Reg,
    next: Reg,
}

enum SliceEnd {
    Constant(u32),
    Runtime(Reg),
}

struct SliceLookup {
    key: Local,
    table: Reg,
    count: u32,
}

struct PreparedSlice<'a> {
    field: usize,
    source: Local,
    start: &'a Value,
    length: &'a Value,
    checked: bool,
    fixed: Option<(Reg, SliceEnd)>,
    padding: Option<Reg>,
    lookup: Option<SliceLookup>,
}

struct PreparedRow<'a> {
    fields: Vec<&'a Value>,
    slices: Vec<PreparedSlice<'a>>,
    forwarded: bool,
}

impl Asm {
    fn slice_lookup(&self, facts: &SliceFacts<'_>, slice: &PreparedSlice<'_>) -> Option<SliceLookup> {
        let Expr::Index { base: starts, index, .. } = &slice.start.value else { return None };
        let Expr::Index { base: lengths, index: other, .. } = &slice.length.value else { return None };
        let key = analysis::local(index)?;
        if analysis::local(other) != Some(key) { return None; }
        let starts = facts.immutable_array(analysis::local(starts)?)?;
        let lengths = facts.immutable_array(analysis::local(lengths)?)?;
        if !(1..=32).contains(&starts.len()) || starts.len() != lengths.len() { return None; }
        let source = literal(facts.initializer(slice.source)?)?;
        let mut data = Vec::new();
        let mut entries = Vec::with_capacity(starts.len());
        for (start, len) in starts.iter().zip(lengths) {
            let start = number(literal(start)?)?;
            let len = number(literal(len)?)?;
            let bytes = source.get(start..start.checked_add(len)?)?;
            let size = len.checked_next_multiple_of(32)?.checked_add(32)?;
            let end = data.len().checked_add(size)?;
            if end > 4096 { return None; }
            entries.push((data.len(), size));
            data.extend(word(len));
            data.extend_from_slice(bytes);
            data.resize(end, 0);
        }
        self.push(&data);
        let base = self.store_words((data.len()/32) as u32);
        data.clear();
        for (offset, size) in entries {
            data.extend((base + offset as u32).to_be_bytes());
            data.extend((size as u32).to_be_bytes());
        }
        data.resize(data.len().next_multiple_of(32), 0);
        self.push(&data);
        let count = starts.len() as u32;
        let bounded = facts.steps.iter().any(|s| matches!(s, Stmt::Decl {
            binding, value: Value { ty: Ty::Uint, value: Expr::Binary {
                op: Token::Percent, right, .. }, .. }
        } if *binding == key && facts.array_divisor(right) == Some(starts.len())));
        Some(SliceLookup { key, table: self.store_words(count.div_ceil(4)), count: if bounded { 0 } else { count } })
    }

    fn read_slice_lookup(&self, lookup: &SliceLookup, key: Reg) -> Reg {
        if lookup.count != 0 {
            self.dup(key, 32);
            self.push_word(lookup.count);
            self.op(LT);
            self.require_top();
        }
        self.dup(key, 32);
        self.push_word(8);
        self.op(MUL);
        self.push_word(lookup.table);
        self.op(ADD);
        self.store(SCRATCH);
        self.push(&[0; 24]);
        self.dup(SCRATCH, 4);
        self.push(&8u32.to_be_bytes());
        self.op(DUP);
        self.store_words(1)
    }

    fn record_padding(&self, len: Reg) -> Reg {
        self.push_word(0);
        self.dup(len, 32);
        self.op(SUB);
        self.push_word(31);
        self.op(AND);
        self.take()
    }

    fn emit_record_tail(&self, ptr: Reg, len: Reg, padding: Reg) {
        self.dup(len, 32);
        self.dup(ptr, 4);
        self.dup(len, 4);
        self.op(DUP);
        self.push(&padding.to_be_bytes());
        self.dup(padding, 4);
        self.op(DUP);
    }

    fn exit_empty_batch(&self, count: Reg, header: u32, selector: Option<[u8; 4]>, op: u8,
                        bound: Option<u32>) {
        let nonempty = self.label();
        if bound.is_some_and(|n| n <= u8::MAX as u32) {
            self.dup(count, 1);
        } else {
            self.push_word(0);
            self.dup(count, 32);
            self.op(LT);
        }
        self.branch_top(nonempty);
        self.push(&header.to_le_bytes());
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.push_word(0);
        self.dup(HP, 4);
        self.push(&(header + 4).to_be_bytes());
        self.op(op);
        self.mark(nonempty);
    }

    fn exit_single_slice(
        &self, count: Reg, base: Reg, current: Reg, len: Reg,
        header: u32, selector: Option<[u8; 4]>, op: u8, checked: bool,
    ) {
        let many = self.label();
        self.push_word(1);
        self.dup(count, 32);
        self.op(LT);
        self.branch_top(many);
        let single = self.checkpoint();
        if !checked { self.check_slice(base, Some(current), len); }
        let data_present = self.label();
        self.push_word(0);
        self.dup(len, 32);
        self.op(LT);
        self.branch_top(data_present);
        self.push(&(header + 128).to_le_bytes());
        if let Some(sig) = selector { self.push(&sig); }
        self.push(&[word(32), word(1), word(32)].concat());
        self.dup(current, 32);
        self.push(&[word(64), word(0)].concat());
        self.dup(HP, 4);
        self.push(&(header + 132).to_be_bytes());
        self.op(op);
        self.mark(data_present);
        self.dup(base, 32);
        self.push_word(32);
        self.op(ADD);
        self.dup(current, 32);
        self.op(ADD);
        let data = self.take();
        self.dup(len, 32);
        self.round_row(160);
        if selector.is_some() { self.push_word(4); self.op(ADD); }
        let size = self.take();
        let total = self.add(size, 4);
        self.dup(size, 32);
        self.push_word(header + 128);
        self.op(SUB);
        self.dup(len, 32);
        self.op(SUB);
        let pad = self.take();
        self.push_length(size);
        if let Some(sig) = selector { self.push(&sig); }
        self.push(&[word(32), word(1), word(32)].concat());
        self.dup(current, 32);
        self.push_word(64);
        self.dup(len, 32);
        self.dup(data, 4);
        self.dup(len, 4);
        self.op(DUP);
        self.push(&count.to_be_bytes());
        self.dup(pad, 4);
        self.op(DUP);
        self.dup(HP, 4);
        self.dup(total, 4);
        self.op(op);
        self.release(single, &[]);
        self.mark(many);
    }

    fn checked_slice_end(&self, current: Reg, base: Reg, count: Reg, len: Reg) -> Reg {
        self.dup(current, 32);
        self.load_word(base);
        self.push_word(1);
        self.op(ADD);
        self.op(LT);
        self.require_top();
        self.dup(count, 32);
        self.load_word(base);
        self.dup(current, 32);
        self.op(SUB);
        self.push_word(2);
        self.op(ADD);
        self.op(LT);
        self.require_top();
        let end = self.bin(current, ADD, count);
        self.dup(len, 32);
        self.load_word(base);
        self.push_word(2);
        self.op(ADD);
        self.dup(end, 32);
        self.op(SUB);
        self.op(LT);
        self.require_top();
        end
    }

    fn write_record_offset(&self, table: &Table) {
        self.dup(table.base, 32);
        self.op(SUB);
        self.dup(table.next, 4);
        self.push(&32u32.to_be_bytes());
        self.op(SWAP);
        self.pop_top(32);
        self.dup(table.next, 32);
        self.push_word(32);
        self.op(ADD);
        self.store(table.next);
    }
}

struct ConsecutiveSlices {
    index: Local,
    start: Local,
    len: Local,
    op: u8,
}

impl ConsecutiveSlices {
    fn parse(steps: &[Stmt], at: usize, plan: &VariableRecord<'_>) -> Option<Self> {
        let [_, Stmt::Assign { target, .. }] = steps else { return None };
        let [id, _] = plan.fields else { return None };
        let Destination::Exit(op) = plan.destination else { return None };
        if plan.multiple || plan.bytes != 1 || id.ty != Ty::Uint || !matches!(at, 1 | 2) {
            return None;
        }
        let index = analysis::local(target)?;
        let len = analysis::local(plan.len).filter(|key| *key != index)?;
        let seed = |v: &Value| match &v.value {
            Expr::Binary { op: Token::Plus, left, right, .. } => {
                let x = analysis::local(left)?;
                let y = analysis::local(right)?;
                if x == index && y != index { Some(y) }
                else if y == index && x != index { Some(x) }
                else { None }
            }
            _ => None,
        };
        let start = seed(id)?;
        if seed(plan.from) != Some(start) { return None; }
        Some(Self { index, start, len, op })
    }
}

struct ConsecutiveEntry<'a> {
    data: &'a [u8],
    count_byte: u32,
    length_byte: u32,
    start: &'a Value,
    advance: bool,
    selector: Option<[u8; 4]>,
    op: u8,
}

impl<'a> ConsecutiveEntry<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        let [prefix @ .., Stmt::While(steps), last] = body else { return None };
        let RecordLoop { at, id, fields, steps } = RecordLoop::parse(&Scope::default(), prefix, steps)?;
        let count = batch_count(prefix, &steps)?;
        let plan = VariableRecord::parse(fields, std::slice::from_ref(last), id)?;
        if plan.guard.is_some() { return None; }
        let seq = ConsecutiveSlices::parse(&steps, at, &plan)?;
        let mut data = None;
        let mut count_byte = None;
        let mut length_byte = None;
        let mut start = None;
        for stmt in prefix {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if *binding == id || *binding == seq.index { continue; }
            if *binding == plan.source {
                data = Some(literal(value)?);
                continue;
            }
            if *binding == count { count_byte = Some(input_byte(value)?); }
            if *binding == seq.len { length_byte = Some(input_byte(value)?); }
            if *binding == seq.start {
                let mut independent = mutation::scalar(value);
                analysis::visit(value, &mut |expr| independent &= !matches!(expr, Expr::Local(_)));
                if !independent { return None; }
                start = Some(value);
            } else if *binding != count && *binding != seq.len {
                return None;
            }
        }
        let facts = SliceFacts { prefix, steps: &steps };
        facts.consecutive_limit(plan.source, seq.start, seq.len, count)?;
        let data = data?;
        if data.len() > u16::MAX as usize { return None; }
        Some(Self {
            data, count_byte: count_byte?, length_byte: length_byte?, start: start?,
            advance: at == 2, selector: plan.selector, op: seq.op,
        })
    }
}

impl Asm {
    fn slice_shape(&self, count: Reg, len: Reg) {
        self.push_word(0);
        self.dup(len, 32);
        self.op(SUB);
        self.push_word(31);
        self.op(AND);
        self.dup(len, 32);
        self.round_row(64);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
    }

    fn slice_stop(&self, count: Reg, cursor: Reg) {
        let stride = cursor - 32;
        self.dup(count, 32);
        self.dup(stride, 32);
        self.op(MUL);
        self.dup(cursor, 32);
        self.op(ADD);
    }
}

struct SliceFrame {
    count: Reg,
    len: Reg,
    current: Reg,
    end: Reg,
    bias: Reg,
    stop: Reg,
    size: Reg,
    total: Reg,
}

impl SliceFrame {
    fn emit(self, a: &Asm, selector: Option<[u8; 4]>, op: u8, output: Option<u32>) {
        let Self { count, len, current, end, bias, stop, size, total } = self;
        let pad = bias + 32;
        let stride = bias + 64;
        let cursor = bias + 96;
        let finish = || {
            if let Some(base) = output { a.push(&base.to_be_bytes()); }
            else { a.dup(HP, 4); }
            a.dup(total, 4);
            a.op(op);
        };
        if output.is_some() {
            a.dup(size, 1);
            a.pair(size + 30, 1, DUP);
            a.pair(size + 29, 1, DUP);
            a.push(&[0]);
        } else {
            a.push_length(size);
        }
        if let Some(sig) = selector { a.push(&sig); }
        a.push_word(32);
        a.dup(count, 32);
        let offsets = a.label();
        a.mark(offsets);
        a.pair(stride, 64, DUP);
        a.op(ADD);
        a.pair(cursor, 32, SWAP);
        if stop == cursor + 32 {
            a.pair(cursor, 64, DUP);
        } else {
            a.dup(cursor, 32);
            a.dup(stop, 32);
        }
        a.op(LT);
        a.branch_top(offsets);
        let empty_rows = a.label();
        if output.is_none() {
            a.dup(len, 32);
            a.push_word(0);
            a.op(EQ);
            a.branch_top(empty_rows);
        }
        let rows = a.label();
        a.mark(rows);
        a.dup(current, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(current, 32, SWAP);
        a.push_word(64);
        a.dup(current, 32);
        a.dup(bias, 32);
        a.op(ADD);
        a.pair(SCRATCH, 32, SWAP);
        a.push_word(0);
        a.op(AND);
        a.dup(len, 32);
        a.op(OR);
        a.dup(SCRATCH, 4);
        a.dup(len, 4);
        a.op(DUP);
        a.push(&pad.to_be_bytes());
        a.dup(pad, 4);
        a.op(DUP);
        if end == current + 32 {
            a.pair(current, 64, DUP);
        } else {
            a.dup(current, 32);
            a.dup(end, 32);
        }
        a.op(LT);
        a.branch_top(rows);
        finish();
        if output.is_some() { return; }
        a.mark(empty_rows);
        a.dup(current, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(current, 32, SWAP);
        a.push(&[word(64), word(0)].concat());
        if end == current + 32 {
            a.pair(current, 64, DUP);
        } else {
            a.dup(current, 32);
            a.dup(end, 32);
        }
        a.op(LT);
        a.branch_top(empty_rows);
        finish();
    }
}

impl Generator<'_> {
    fn consecutive_entry(&self, plan: ConsecutiveEntry<'_>) -> Result<()> {
        let a = &self.a;
        let raw = a.peak();
        let count = raw + 32;
        let len = count + 32;
        let current = len + 32;
        let end = current + 32;
        let bias = end + 32;
        let header: u32 = if plan.selector.is_some() { 68 } else { 64 };
        let live = a.label();
        a.op(CALLVALUE);
        a.pair(raw + plan.count_byte, 1, DUP);
        a.branch_top(live);
        a.push(&header.to_le_bytes());
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push_word(32);
        a.push_word(0);
        a.pair(count, header + 4, plan.op);
        a.mark(live);
        for lane in [plan.count_byte, plan.length_byte] {
            a.push(&[0; 31]);
            a.pair(raw + lane, 1, DUP);
        }
        self.stack(&Scope::default(), plan.start, 32, 0)?;
        if plan.advance { a.push_word(1); a.op(ADD); }
        a.dup(current, 32);
        a.dup(count, 32);
        a.op(ADD);
        a.dup(end, 32);
        a.dup(len, 32);
        a.op(ADD);
        a.push_word(plan.data.len() as u32 + 2);
        a.op(LT);
        a.require_top();

        let general = a.label();
        a.dup(len, 1);
        a.branch_top(general);
        a.dup(count, 32);
        a.push_word(1);
        a.op(GT);
        let many = a.label();
        a.branch_top(many);
        a.push(&(header + 128).to_le_bytes());
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push(&[word(32), word(1), word(32)].concat());
        a.dup(current, 32);
        a.push(&[word(64), word(0)].concat());
        a.pair(bias, header + 132, plan.op);
        a.mark(many);
        let rows = a.label();
        let total = bias;
        let base = total + 32;
        for n in 2..=8 {
            let next = a.label();
            a.dup(count, 32);
            a.push_word(n);
            a.op(GT);
            a.branch_top(next);
            let size = header + n * 128;
            a.push_word(size + 4);
            a.push(&size.to_le_bytes());
            if let Some(sig) = plan.selector { a.push(&sig); }
            a.push_word(32);
            a.push_word(n);
            for index in 0..n { a.push_word(n * 32 + index * 96); }
            a.jump(rows);
            a.mark(next);
        }
        a.jump(general);
        a.mark(rows);
        a.dup(current, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(current, 32, SWAP);
        a.push(&[word(64), word(0)].concat());
        a.pair(current, 64, DUP);
        a.op(LT);
        a.branch_top(rows);
        a.push(&base.to_be_bytes());
        a.dup(total, 4);
        a.op(plan.op);
        a.mark(general);
        let cursor = bias + 96;
        let stop = cursor + 32;
        let size = stop + 32;
        let total = size + 32;
        let data = total + 32;
        a.push_word(data - 1);
        a.slice_shape(count, len);
        a.slice_stop(count, cursor);
        a.dup(stop, 32);
        a.push_word(header);
        a.op(ADD);
        a.dup(size, 32);
        a.push_word(4);
        a.op(ADD);
        a.push(plan.data);
        let output = data + plan.data.len() as u32;
        SliceFrame { count, len, current, end, bias, stop, size, total }
            .emit(a, plan.selector, plan.op, Some(output));
        Ok(())
    }

    fn consecutive_slices(&self, scope: &Scope, prefix: &[Stmt], steps: &[Stmt], at: usize,
                          plan: &VariableRecord<'_>, count: Local) -> bool {
        let Some(ConsecutiveSlices { start, len, op, .. }) = ConsecutiveSlices::parse(steps, at, plan)
            else { return false };
        let facts = SliceFacts { prefix, steps };
        let bound = facts.consecutive_limit(plan.source, start, len, count);
        let count_bound = facts.count_bound(count);
        let a = &self.a;
        let mark = a.checkpoint();
        let count = scope.vars[&count];
        let len = scope.vars[&len];
        let base = scope.vars[&plan.source];
        let header: u32 = if plan.selector.is_some() { 68 } else { 64 };
        a.exit_empty_batch(count, header, plan.selector, op, count_bound);
        let current = a.add(scope.vars[&start], (at == 2) as u32);
        let checked_end = bound.map(|limit| {
            let end = a.bin(current, ADD, count);
            a.dup(end, 32);
            a.dup(len, 32);
            a.op(ADD);
            a.push_word(limit);
            a.op(LT);
            a.require_top();
            end
        });
        a.exit_single_slice(count, base, current, len, header, plan.selector, op, checked_end.is_some());
        let end = checked_end.unwrap_or_else(|| a.checked_slice_end(current, base, count, len));
        a.dup(base, 32);
        a.push_word(31);
        a.op(ADD);
        a.slice_shape(count, len);
        let bias = a.store_words(4);
        a.slice_stop(count, bias + 96);
        let stop = a.take();
        let size = a.add(stop, header);
        let total = a.add(size, 4);
        SliceFrame { count, len, current, end, bias, stop, size, total }
            .emit(a, plan.selector, op, None);
        a.release(mark, &[]);
        true
    }

    fn first_stride(&self, scope: &Scope, steps: &[Stmt], plan: &VariableRecord<'_>, width: u32) -> Option<Reg> {
        if !plan.multiple { return None; }
        let len = plan.fields.iter().find_map(|field| match &field.value {
            Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } => Some(&args[2]),
            _ => None,
        })?;
        let id = analysis::local(len)?;
        let &reg = scope.vars.get(&id)?;
        if analysis::any_value(steps, &|v, write| write && analysis::local(v) == Some(id)) {
            return None;
        }
        self.a.dup(reg, 32);
        self.a.round_row(width);
        Some(self.a.take())
    }

    fn append_snapshot(
        &self, scope: &Scope, edit: &RecordEdit<'_>, table: &Table, count: Reg, len: Reg,
    ) -> Result<Reg> {
        let a = &self.a;
        let start = a.add(table.output, 4);
        let done = a.label();
        if let Some(condition) = edit.guard {
            let apply = a.label();
            self.stack(scope, condition, 1, 0)?;
            a.branch_top(apply);
            a.append_mem(start, len);
            a.jump(done);
            a.mark(apply);
        }
        let index = self.slice_operand(scope, edit.index)?;
        a.dup(index, 32);
        a.dup(count, 32);
        a.op(LT);
        a.require_top();
        a.dup(table.base, 32);
        a.dup(index, 32);
        a.push_word(32);
        a.op(MUL);
        a.op(ADD);
        let slot = a.take();
        let row = a.bin(table.base, ADD, a.read(slot, 32));
        let field = a.add(row, edit.offset);
        if let Some(following) = &edit.following {
            let end = a.copy(HP);
            let tail = a.bin(row, ADD, a.read(field, 32));
            a.load_word(tail);
            a.round_row(0);
            let suffix = a.bin(tail, ADD, a.take());
            a.append_mem(start, a.bin(tail, SUB, start));
            self.append_replacement(scope, edit.replacement)?;
            let delta = a.bin(HP, SUB, a.bin(suffix, ADD, len));
            a.append_mem(suffix, a.bin(end, SUB, suffix));
            let adjust = |ptr| a.write(ptr, a.bin(a.read(ptr, 32), ADD, delta), 32);
            if !following.is_empty() {
                let copy = a.bin(row, ADD, len);
                for &offset in following { adjust(a.add(copy, offset)); }
            }
            let remaining = a.bin(count, SUB, a.add(index, 1));
            let cursor = a.bin(slot, ADD, len);
            a.repeat(remaining, |_| {
                a.set(cursor, a.add(cursor, 32));
                adjust(cursor);
                Ok(())
            })?;
        } else {
            let value = self.slice_operand(scope, edit.replacement)?;
            a.append_mem(start, len);
            a.write(a.bin(field, ADD, len), value, 32);
        }
        a.mark(done);
        Ok(a.bin(HP, SUB, start))
    }

    fn append_replacement(&self, scope: &Scope, replacement: &Value) -> Result<()> {
        let a = &self.a;
        if let Some(bytes) = literal(replacement) {
            let padded = bytes.len().next_multiple_of(32);
            a.push_word(u32::try_from(bytes.len())?);
            a.push(bytes);
            if padded != bytes.len() { a.push(&[0; 32][..padded - bytes.len()]); }
            a.bump(u32::try_from(padded + 32)?);
        } else {
            let ptr = self.slice_operand(scope, replacement)?;
            let len = a.length(ptr);
            let pad = a.record_padding(len);
            let size = a.add(a.bin(len, ADD, pad), 32);
            a.emit_record_tail(a.add(ptr, 32), len, pad);
            a.advance(size);
        }
        Ok(())
    }

    fn exit_single_record(
        &self, scope: &Scope, facts: &SliceFacts<'_>, at: usize, plan: &VariableRecord<'_>,
        count: Reg, width: u32, op: u8,
    ) -> Result<()> {
        let [_, Stmt::Assign { target, .. }] = facts.steps else { return Ok(()) };
        let Some(index) = analysis::local(target) else { return Ok(()) };
        if plan.multiple || !matches!(at, 1 | 2) { return Ok(()); }
        let mut nodes = 0;
        for (i, field) in plan.fields.iter().enumerate() {
            if i != plan.bytes && !mutation::scalar(field) { return Ok(()); }
            analysis::visit(field, &mut |_| nodes += 1);
            if nodes > 64 { return Ok(()); }
        }
        let a = &self.a;
        let many = a.label();
        a.push_word(1);
        a.dup(count, 32);
        a.op(LT);
        a.branch_top(many);
        let mark = a.checkpoint();
        let mut inner = scope.clone();
        if at == 2 { inner.vars.insert(index, count); }
        let (ptr, len) = self.record_slice(&inner, facts, plan.source, plan.from, plan.len, plan.checked)?;
        let pad = a.record_padding(len);
        a.dup(len, 32);
        a.round_row(96 + width);
        if plan.selector.is_some() { a.push_word(4); a.op(ADD); }
        let size = a.take();
        let total = a.add(size, 4);
        a.push_length(size);
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push(&[word(32), word(1), word(32)].concat());
        for (i, field) in plan.fields.iter().enumerate() {
            if i == plan.bytes {
                a.push_word(width);
            } else {
                let depth = if plan.selector.is_some() { 104 } else { 100 };
                self.stack(&inner, field, 32, depth + i as u32 * 32)?;
            }
        }
        a.emit_record_tail(ptr, len, pad);
        a.dup(HP, 4);
        a.dup(total, 4);
        a.op(op);
        a.release(mark, &[]);
        a.mark(many);
        Ok(())
    }

    fn variable_batch(&self, scope: &Scope, setup: &[Stmt], mut steps: Block, at: usize, plan: VariableRecord<'_>,
                      limit: Option<Local>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        let width = u32::try_from(plan.fields.len())?.checked_mul(32).context("record too wide")?;
        let prefix = match plan.destination {
            Destination::Exit(_) => 4,
            Destination::Bytes(..) => 32,
        };
        let count = limit.map_or_else(|| a.num(0), |id| scope.vars[&id]);
        let packed = plan.nested || plan.multiple && plan.fields.iter().filter(|f| slice_args(f).is_some()).count() > 2;
        let mut at = at;
        if packed && limit.is_some() && plan.edit.is_none() && at + 1 == steps.len() && at > 0
            && let Stmt::Decl { binding, value: increment } = &steps[at - 1]
            && let Stmt::Assign { target, value } = &steps[at]
            && analysis::local(value) == Some(*binding)
            && let Some(counter) = analysis::local(target)
            && !plan.fields.iter().any(|field| references(field, counter))
        {
            let alias = Stmt::Decl { binding: *binding, value: target.clone() };
            let advance = Stmt::Assign { target: target.clone(), value: increment.clone() };
            steps[at - 1] = advance;
            steps[at] = alias;
            at += 1;
        }
        let facts = SliceFacts { prefix: setup, steps: &steps };
        let bound = limit.and_then(|id| facts.count_bound(id));
        let nonempty = limit.is_some() && limit == scope.nonempty_batch;
        let end = a.label();
        let header = if plan.selector.is_some() { 68 } else { 64 };
        let nonempty_index = if limit.is_some() && plan.edit.is_none()
            && let Some(Stmt::Decl { binding, .. }) = setup.last()
        {
            if let Destination::Exit(op) = plan.destination {
                if !nonempty { a.exit_empty_batch(count, header, plan.selector, op, bound); }
                self.exit_single_record(scope, &facts, at, &plan, count, width, op)?;
            }
            Some(scope.vars[binding])
        } else {
            None
        };
        let minimum = width.checked_add(if plan.multiple { 96 } else { 64 })
            .context("record too wide")?;
        let empty = (!nonempty && matches!(plan.destination, Destination::Bytes(..))).then_some(end);
        let table = limit.map(|_| a.reserve_table(count, plan.selector, prefix, minimum, empty, bound));
        let start = table.is_none().then(|| a.copy(HP));
        let mut packed_offsets = if packed && nonempty_index.is_some() && at == steps.len() {
            PackedOffsets::plan(scope, &facts, plan.fields)
        } else { None };
        if let Some(layout) = &mut packed_offsets { layout.prepare(scope, count, a); }
        let regular = !plan.nested && packed_offsets.is_none();
        let first_stride = if regular { self.first_stride(scope, &steps, &plan, width) } else { None };
        let mut row = if regular { self.prepare_row(scope, &facts, at, plan.fields, first_stride) } else { None };
        if at == steps.len() && nonempty_index.is_some() && let Some(row) = &mut row {
            for slice in &mut row.slices {
                if slice.checked && let Some((width, end)) = facts.last_slice_bound(scope, slice) {
                    a.dup(count, 32);
                    a.dup(width, 32);
                    a.op(ADD);
                    a.push_word(end);
                    a.op(LT);
                    a.require_top();
                    slice.checked = false;
                }
            }
        }
        let before = at - usize::from(row.as_ref().is_some_and(|r| r.forwarded));
        let head = a.label();
        let mut inner = scope.clone();
        inner.jumps = Some((head, end));
        a.mark(head);
        for position in usize::from(nonempty_index.is_some())..before {
            let stmt = &steps[position];
            if position + 1 == at
                && let Stmt::Decl { binding, value } = stmt
                && let Some(source) = analysis::local(value)
                && !analysis::any_value(&steps, &|v, write| write && references(v, *binding))
                && !analysis::any_value(&steps[at..], &|v, write| write && references(v, source))
            {
                let reg = inner.vars[&source];
                inner.vars.insert(*binding, reg);
                continue;
            }
            let checked = facts.checked_step(stmt);
            let stmt = checked.as_ref().unwrap_or(stmt);
            if !self.projected_statement(&mut inner, stmt)? {
                self.statement(&mut inner, stmt)?;
            }
        }
        let empty_source = !plan.multiple && facts.initializer(plan.source)
            .and_then(literal).is_some_and(|bytes| bytes.is_empty());
        if let Some(layout) = packed_offsets {
            layout.emit(self, &inner, table.as_ref().context("missing array offsets")?)?;
        } else if let Some(row) = row {
            let terminal = match (&plan.destination, nonempty_index) {
                (Destination::Exit(op), Some(index)) if at == steps.len() && !plan.multiple =>
                    Some((index, count, *op)),
                _ => None,
            };
            self.emit_prepared_row(&inner, &facts, &row, width, first_stride, table.as_ref(), terminal)?;
            if terminal.is_some() {
                a.jump(head);
                a.mark(end);
                a.release(mark, &[]);
                return Ok(());
            }
        } else {
            if let Some(table) = &table {
                a.dup(HP, 32);
                a.write_record_offset(table);
            }
            self.variable_row(&inner, &plan, width, first_stride, &facts)?;
        }
        if table.is_none() {
            a.dup(count, 32);
            a.push_word(1);
            a.op(ADD);
            a.store(count);
        }
        self.block(&inner, &steps.split_off(at))?;
        if let Some(index) = nonempty_index {
            a.dup(index, 32);
            a.dup(count, 32);
            a.op(LT);
            a.branch_top(head);
        } else {
            a.jump(head);
        }
        a.mark(end);
        if let Some(table) = table {
            let total = a.bin(HP, SUB, table.output);
            a.dup(total, 32);
            a.push_word(prefix);
            a.op(SUB);
            let len = a.take();
            let op = match plan.destination {
                Destination::Bytes(id, tail) => {
                    a.write(table.output, len, 32);
                    return self.consume_packed(scope, mark, table.output, id, tail);
                }
                Destination::Exit(op) => op,
            };
            let (len, total) = if let Some(edit) = &plan.edit {
                let doubled = self.append_snapshot(scope, edit, &table, count, len)?;
                (doubled, a.add(doubled, prefix))
            } else {
                (len, total)
            };
            a.push_length(len);
            a.dup(table.output, 4);
            a.push(&4u32.to_be_bytes());
            a.op(SWAP);
            a.pop_top(4);
            a.dup(table.output, 4);
            a.dup(total, 4);
            a.op(op);
            a.release(mark, &[]);
            return Ok(());
        }
        let start = start.context("missing variable record start")?;
        let size = a.bin(HP, SUB, start);
        let encoded = a.label();
        if let Some(condition) = plan.guard {
            if !plan.native_first {
                self.stack(scope, condition, 1, 0)?;
                a.branch_top(encoded);
            }
            if let Some((condition, op)) = plan.native {
                let native = a.label();
                let skip = a.label();
                self.stack(scope, condition, 1, 0)?;
                a.branch_top(native);
                a.jump(skip);
                a.mark(native);
                a.native_rows(start, count, width, plan.fields, op)?;
                a.mark(skip);
            }
            if plan.native_first {
                self.stack(scope, condition, 1, 0)?;
                a.branch_top(encoded);
            }
            self.block(scope, &plan.rest.to_vec())?;
        }
        let done = a.label();
        if plan.guard.is_some() { a.jump(done); }
        a.mark(encoded);
        if let Destination::Exit(op) = plan.destination {
            a.exit_empty_batch(count, header, plan.selector, op, None);
        }
        let scan = if plan.multiple { plan.bytes as u32 * 32 } else { width };
        a.dup(count, 32);
        a.push_word(32);
        a.op(MUL);
        let offsets = if empty_source {
            a.take()
        } else {
            a.dup(start, 32);
            a.push_word(scan);
            a.op(ADD);
            a.store_words(2)
        };
        a.dup(size, 32);
        a.dup(offsets, 32);
        a.op(ADD);
        a.push_word(header);
        a.op(ADD);
        let (len, cursor, bias) = if empty_source {
            a.dup(offsets, 32);
            a.dup(size, 32);
            a.op(ADD);
            (a.store_words(2), offsets, None)
        } else {
            let cursor = offsets + 32;
            a.dup(cursor, 32);
            a.dup(offsets, 32);
            a.op(SUB);
            let len = a.store_words(2);
            (len, cursor, Some(len + 32))
        };
        let total = a.add(len, prefix);
        let output = match plan.destination {
            Destination::Exit(_) => {
                a.push_length(len);
                HP
            }
            Destination::Bytes(..) => {
                let ptr = a.copy(HP);
                a.dup(len, 32);
                ptr
            }
        };
        if let Some(sig) = plan.selector { a.push(&sig); }
        a.push_word(32);
        a.dup(count, 32);
        if let Some(bias) = bias {
            a.variable_offsets(cursor, bias, scan, plan.multiple, matches!(plan.destination, Destination::Bytes(..)));
        } else {
            a.uniform_offsets(cursor, len + 32, width + 32);
        }
        a.dup(start, 4);
        a.dup(size, 4);
        a.op(DUP);
        match plan.destination {
            Destination::Bytes(id, tail) => {
                a.advance(total);
                a.mark(done);
                return self.consume_packed(scope, mark, output, id, tail);
            }
            Destination::Exit(op) => {
                a.dup(output, 4);
                a.dup(total, 4);
                a.op(op);
            }
        }
        a.mark(done);
        a.release(mark, &[]);
        Ok(())
    }

    fn consume_packed(&self, scope: &Scope, mark: usize, ptr: Reg, id: Local, tail: &Block) -> Result<()> {
        self.a.release(mark, &[ptr]);
        let mut packed = scope.clone();
        packed.vars.insert(id, ptr);
        self.block(&packed, tail)
    }

    fn slice_operand(&self, scope: &Scope, value: &Value) -> Result<Reg> {
        if let Some(id) = analysis::local(value) { return Ok(scope.vars[&id]); }
        self.expr(scope, value)
    }

    fn prepare_row<'a>(
        &self, scope: &Scope, facts: &SliceFacts<'a>, at: usize, fields: &'a [Value],
        first_stride: Option<Reg>,
    ) -> Option<PreparedRow<'a>> {
        let mut slices = Vec::new();
        for (field, value) in fields.iter().enumerate() {
            if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } = &value.value {
                if slices.len() >= 2 || !slices.is_empty() && first_stride.is_none() {
                    return None;
                }
                slices.push(PreparedSlice {
                    field, source: analysis::local(&args[0])?, start: &args[1], length: &args[2],
                    checked: !matches!(checks, Checks::Proven), fixed: None, padding: None, lookup: None,
                });
            } else if !mutation::scalar(value) {
                return None;
            }
        }
        let a = &self.a;
        let lookup = slices.len() == 1 && at < facts.steps.len();
        for slice in &mut slices {
            if lookup { slice.lookup = a.slice_lookup(facts, slice); }
            if slice.lookup.is_some() { continue; }
            if let Some(&base) = scope.vars.get(&slice.source)
                && let Some(limit) = facts.slice_limit(slice.source, slice.start)
            {
                if let Some(start) = literal(slice.start).and_then(number).map(|n| n as u32)
                    && let Some(bias) = start.checked_add(32)
                {
                    slice.fixed = Some((a.add(base, bias), SliceEnd::Constant(limit - start)));
                } else if let Some(start) = analysis::local(slice.start)
                    && facts.initializer(start).is_some()
                    && let Some(&offset) = scope.vars.get(&start)
                {
                    a.dup(base, 32);
                    a.push_word(32);
                    a.op(ADD);
                    a.dup(offset, 32);
                    a.op(ADD);
                    a.push_word(limit);
                    a.dup(offset, 32);
                    a.op(SUB);
                    let ptr = a.store_words(2);
                    slice.fixed = Some((ptr, SliceEnd::Runtime(ptr + 32)));
                }
            }
            if let Some(id) = analysis::local(slice.length)
                && let Some(&len) = scope.vars.get(&id)
                && !analysis::any_value(facts.steps, &|v, write| write && references(v, id))
            {
                slice.padding = Some(a.record_padding(len));
            }
        }
        let mut row = PreparedRow { fields: fields.iter().collect(), slices, forwarded: false };
        if let Some(Stmt::Decl { binding, value }) = facts.steps[..at].last()
            && mutation::scalar(value)
            && !analysis::escapes(&facts.steps[at..], &[*binding])
            && fields.iter().map(|v| analysis::uses(v, *binding)).sum::<usize>() == 1
            && let Some(index) = fields.iter().position(|v| analysis::local(v) == Some(*binding))
        {
            row.fields[index] = value;
            row.forwarded = true;
        }
        Some(row)
    }

    fn emit_prepared_row(
        &self, scope: &Scope, facts: &SliceFacts<'_>, row: &PreparedRow<'_>,
        width: u32, first_stride: Option<Reg>, table: Option<&Table>,
        terminal: Option<(Reg, Reg, u8)>,
    ) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        if let [slice] = row.slices.as_slice() && let Some(lookup) = &slice.lookup {
            let entry = a.read_slice_lookup(lookup, scope.vars[&lookup.key]);
            for (i, value) in row.fields.iter().enumerate() {
                if i == slice.field { a.push_word(width); }
                else { self.stack(scope, value, 32, i as u32 * 32)?; }
            }
            a.dup(entry, 8);
            a.op(DUP);
            a.dup(HP, 32);
            a.push_word(width);
            a.op(ADD);
            a.push(&[0; 28]);
            a.dup(entry, 4);
            a.op(ADD);
            if let Some(table) = table {
                a.pair(HP, 32, SWAP);
                a.write_record_offset(table);
            } else {
                a.store(HP);
            }
            a.release(mark, &[]);
            return Ok(());
        }
        let mut tails = Vec::with_capacity(row.slices.len());
        for slice in &row.slices {
            let (ptr, len) = if let Some((ptr, limit)) = &slice.fixed {
                let len = self.slice_operand(scope, slice.length)?;
                if slice.checked {
                    a.dup(len, 32);
                    match limit {
                        SliceEnd::Constant(n) => a.push_word(*n),
                        SliceEnd::Runtime(reg) => a.dup(*reg, 32),
                    }
                    a.op(LT);
                    a.require_top();
                }
                (*ptr, len)
            } else {
                self.record_slice(scope, facts, slice.source, slice.start, slice.length, slice.checked)?
            };
            let pad = slice.padding.unwrap_or_else(|| a.record_padding(len));
            tails.push((ptr, len, pad));
        }
        let emit = || -> Result<()> {
            for (i, value) in row.fields.iter().enumerate() {
                if row.slices[0].field == i {
                    a.push_word(width);
                } else if row.slices.get(1).is_some_and(|s| s.field == i) {
                    a.dup(first_stride.context("missing second tail offset")?, 32);
                } else {
                    self.stack(scope, value, 32, i as u32 * 32)?;
                }
            }
            for &(ptr, len, pad) in &tails {
                a.emit_record_tail(ptr, len, pad);
            }
            Ok(())
        };
        let &(_, len, pad) = tails.last().context("missing record tail")?;
        if let Some((index, count, op)) = terminal {
            let table = table.context("missing output table")?;
            let more = a.label();
            a.dup(index, 32);
            a.dup(count, 32);
            a.op(LT);
            a.branch_top(more);
            a.dup(HP, 32);
            a.dup(table.base, 32);
            a.op(SUB);
            a.dup(table.next, 4);
            a.push(&32u32.to_be_bytes());
            a.op(SWAP);
            a.pop_top(32);
            a.dup(HP, 32);
            a.dup(table.output, 32);
            a.op(SUB);
            a.push_word(width + 28);
            a.op(ADD);
            a.dup(len, 32);
            a.op(ADD);
            a.dup(pad, 32);
            a.op(ADD);
            let length = a.take();
            let total = a.add(length, 4);
            a.push_length(length);
            a.dup(table.output, 4);
            a.push(&4u32.to_be_bytes());
            a.op(SWAP);
            a.pop_top(4);
            emit()?;
            a.dup(table.output, 4);
            a.dup(total, 4);
            a.op(op);
            a.mark(more);
        }
        emit()?;
        a.dup(HP, 32);
        if let Some(offset) = first_stride {
            a.dup(offset, 32);
            a.op(ADD);
        }
        a.dup(len, 32);
        a.round_row(if first_stride.is_some() { 0 } else { width });
        a.op(ADD);
        if let Some(table) = table {
            a.pair(HP, 32, SWAP);
            a.write_record_offset(table);
        } else {
            a.store(HP);
        }
        a.release(mark, &[]);
        Ok(())
    }

    fn record_slice(
        &self, scope: &Scope, facts: &SliceFacts<'_>, source: Local,
        start: &Value, length: &Value, checked: bool,
    ) -> Result<(Reg, Reg)> {
        let a = &self.a;
        let base = scope.vars[&source];
        let limit = facts.slice_limit(source, start);
        let fixed = literal(start).and_then(number).map(|n| n as u32)
            .filter(|n| *n == 0 || limit.is_some() && *n <= u32::MAX - 32);
        let offset = if fixed.is_none() { Some(self.slice_operand(scope, start)?) } else { None };
        let len = self.slice_operand(scope, length)?;
        if checked {
            if let Some(limit) = limit {
                a.dup(len, 32);
                a.push_word(limit - fixed.unwrap_or_default());
                if let Some(reg) = offset { a.dup(reg, 32); a.op(SUB); }
                a.op(LT);
                a.require_top();
            } else {
                a.check_slice(base, offset, len);
            }
        }
        a.dup(base, 32);
        a.push_word(32 + fixed.unwrap_or_default());
        a.op(ADD);
        if let Some(reg) = offset { a.dup(reg, 32); a.op(ADD); }
        Ok((a.take(), len))
    }

    fn multiple_tails(
        &self, scope: &Scope, plan: &VariableRecord<'_>, width: u32, first_stride: Option<Reg>,
        facts: &SliceFacts<'_>,
    ) -> Result<()> {
        let a = &self.a;
        let mut tails: Vec<(Reg, Reg, Reg, Option<Reg>)> = Vec::new();
        let mut pending = 0;
        for (index, field) in plan.fields.iter().enumerate() {
            if let Expr::Call { target: Target::Builtin(Builtin::Slice), args, checks } = &field.value {
                if pending > 0 { a.bump(pending); }
                pending = 0;
                let source = analysis::local(&args[0]).context("missing slice source")?;
                let (ptr, len) = self.record_slice(scope, facts, source, &args[1], &args[2],
                    !matches!(checks, Checks::Proven))?;
                let padding = a.record_padding(len);
                if tails.len() == 1 && let Some(next) = first_stride {
                    a.dup(next, 32);
                    tails.push((ptr, len, padding, Some(next)));
                } else if let Some(&(_, previous, _, offset)) = tails.last() {
                    a.dup(previous, 32);
                    a.round_row(if offset.is_none() { width } else { 0 });
                    if let Some(reg) = offset { a.dup(reg, 32); a.op(ADD); }
                    if index == plan.bytes {
                        tails.push((ptr, len, padding, None));
                    } else {
                        let next = a.take();
                        tails.push((ptr, len, padding, Some(next)));
                        a.dup(next, 32);
                    }
                } else {
                    a.push_word(width);
                    tails.push((ptr, len, padding, None));
                }
            } else {
                self.stack(scope, field, 32, pending)?;
            }
            pending += 32;
        }
        for &(data, len, padding, _) in &tails {
            a.emit_record_tail(data, len, padding);
        }
        a.dup(HP, 32);
        if let Some(next) = first_stride {
            a.dup(next, 32);
            a.op(ADD);
            if pending < width {
                a.push_word(width - pending);
                a.op(SUB);
            }
        } else {
            a.push_word(pending);
            a.op(ADD);
        }
        for (_, len, _, _) in tails.into_iter().skip(usize::from(first_stride.is_some())) {
            a.dup(len, 32);
            a.round_row(0);
            a.op(ADD);
        }
        a.store(HP);
        Ok(())
    }

    fn nested_row(&self, scope: &Scope, fields: &[Value], facts: &SliceFacts<'_>) -> Result<()> {
        let a = &self.a;
        let mark = a.checkpoint();
        let width = u32::try_from(fields.len())?.checked_mul(32).context("record too wide")?;
        let base = a.copy(HP);
        a.push(&vec![0; width as usize]);
        a.bump(width);
        for (i, field) in fields.iter().enumerate() {
            let scratch = a.checkpoint();
            let slot = a.add(base, i as u32 * 32);
            if let Some((source, from, len, checked)) = slice_args(field) {
                a.write(slot, a.bin(HP, SUB, base), 32);
                let (ptr, len) = self.record_slice(scope, facts, source, from, len, checked)?;
                let padding = a.record_padding(len);
                let size = a.add(a.bin(len, ADD, padding), 32);
                a.emit_record_tail(ptr, len, padding);
                a.advance(size);
            } else if let Expr::Call { target: Target::Constructor, args, .. } = &field.value {
                a.write(slot, a.bin(HP, SUB, base), 32);
                self.nested_row(scope, args, facts)?;
            } else {
                self.stack(scope, field, 32, 0)?;
                a.write(slot, a.take(), 32);
            }
            a.release(scratch, &[]);
        }
        a.release(mark, &[]);
        Ok(())
    }

    fn variable_row(&self, scope: &Scope, plan: &VariableRecord<'_>, width: u32,
                    first_stride: Option<Reg>, facts: &SliceFacts<'_>) -> Result<()> {
        if plan.nested { return self.nested_row(scope, plan.fields, facts); }
        let a = &self.a;
        let mark = a.checkpoint();
        if plan.multiple {
            self.multiple_tails(scope, plan, width, first_stride, facts)?;
            a.release(mark, &[]);
            return Ok(());
        }
        let mut data = None;
        for (i, field) in plan.fields.iter().enumerate() {
            if i != plan.bytes {
                self.stack(scope, field, 32, i as u32 * 32)?;
                continue;
            }
            if i != 0 { a.bump(i as u32 * 32); }
            let (ptr, len) = self.record_slice(scope, facts, plan.source,
                plan.from, plan.len, plan.checked)?;
            data = Some((ptr, len, a.record_padding(len)));
            a.push_word(width);
        }
        let (ptr, len, padding) = data.context("missing record tail")?;
        a.emit_record_tail(ptr, len, padding);
        a.dup(HP, 32);
        a.dup(len, 32);
        a.round_row(width - plan.bytes as u32 * 32);
        a.op(ADD);
        a.store(HP);
        a.release(mark, &[]);
        Ok(())
    }
}

impl Asm {
    fn check_slice(&self, base: Reg, from: Option<Reg>, len: Reg) {
        if let Some(from) = from {
            self.dup(from, 32);
            self.load_word(base);
            self.push_word(1);
            self.op(ADD);
            self.op(LT);
            self.require_top();
        }
        self.dup(len, 32);
        self.load_word(base);
        if let Some(from) = from { self.dup(from, 32); self.op(SUB); }
        self.push_word(1);
        self.op(ADD);
        self.op(LT);
        self.require_top();
    }

    fn reserve_table(&self, count: Reg, selector: Option<[u8; 4]>, prefix: u32, minimum: u32,
                     empty: Option<Label>, bound: Option<u32>) -> Table {
        if bound.is_none_or(|n| n > u32::MAX / minimum) {
            self.dup(count, 32);
            self.push_word(u32::MAX / minimum + 1);
            self.op(LT);
            self.require_top();
        }
        let output = self.copy(HP);
        self.push(&[0; 32][..prefix as usize]);
        if let Some(sig) = selector { self.push(&sig); }
        self.push_word(32);
        self.dup(count, 32);
        self.bump(prefix + if selector.is_some() { 68 } else { 64 });
        if let Some(exit) = empty {
            self.dup(count, 32);
            self.push_word(0);
            self.op(EQ);
            self.branch_top(exit);
        }
        self.dup(HP, 32);
        self.dup(HP, 32);
        self.dup(count, 32);
        self.push_word(32);
        self.op(MUL);
        let base = self.store_words(3);
        let next = base + 32;
        let size = base + 64;
        let bulk = self.label();
        let head = self.label();
        let done = self.label();
        self.dup(count, 32);
        self.dup(base, 32);
        self.push_word(32);
        self.op(DIV);
        self.op(LT);
        self.branch_top(bulk);
        let remaining = self.copy(count);
        self.mark(head);
        self.dup(remaining, 32);
        self.push_word(0);
        self.op(EQ);
        self.branch_top(done);
        self.dup(remaining, 32);
        self.push_word(1);
        self.op(SUB);
        self.pair(remaining, 32, SWAP);
        self.jump(head);
        self.mark(bulk);
        self.push(&0u32.to_be_bytes());
        self.dup(size, 4);
        self.op(DUP);
        self.mark(done);
        self.advance(size);
        Table { output, base, next }
    }

    fn push_length(&self, len: Reg) {
        for i in 0..4 { self.pair(len + 31 - i, 1, DUP); }
    }

    fn round_row(&self, width: u32) {
        self.push_word(width + 63);
        self.op(ADD);
        let mut mask = [255; 32];
        mask[31] = 224;
        self.push(&mask);
        self.op(AND);
    }

    fn uniform_offsets(&self, cursor: Reg, stop: Reg, stride: u32) {
        let head = self.label();
        let end = self.label();
        self.mark(head);
        self.dup(cursor, 32);
        self.dup(stop, 32);
        self.op(EQ);
        self.branch_top(end);
        self.dup(cursor, 32);
        self.push_word(stride);
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.jump(head);
        self.mark(end);
    }

    fn variable_offsets(&self, cursor: Reg, bias: Reg, width: u32, indirect: bool, may_be_empty: bool) {
        let next = self.label();
        let done = self.label();
        if may_be_empty {
            self.dup(cursor, 32);
            self.dup(HP, 32);
            self.op(GT);
            self.branch_top(done);
        }
        self.mark(next);
        self.dup(cursor, 32);
        self.load_word(cursor);
        if indirect {
            self.op(ADD);
            self.push_word(width);
            self.op(SUB);
            self.pair(SCRATCH, 32, SWAP);
            self.push_word(0);
            self.op(AND);
            self.load_word(SCRATCH);
            self.op(OR);
            self.round_row(width);
            self.dup(SCRATCH, 32);
        } else {
            self.round_row(width);
        }
        self.op(ADD);
        self.pair(cursor, 32, SWAP);
        self.dup(bias, 32);
        self.op(SUB);
        self.dup(cursor, 32);
        self.dup(HP, 32);
        self.op(LT);
        self.branch_top(next);
        self.mark(done);
    }

    fn native_rows(&self, start: Reg, count: Reg, width: u32, fields: &[Value], op: u8) -> Result<()> {
        let output = self.copy(HP);
        let cursor = self.copy(start);
        let fixed = fields.iter().map(|v| values::width(&v.ty).unwrap_or(4)).sum();
        self.push_length(count);
        self.bump(4);
        self.repeat(count, |_| {
            let len = self.length(self.add(cursor, width));
            let size = self.add(len, fixed);
            let total = self.add(size, 4);
            let parts = fields.iter().enumerate().map(|(i, field)| {
                let n = values::width(&field.ty);
                let end = n.map_or(width + 32, |n| 32 * (i as u32 + 1) - n);
                (self.add(cursor, end), n)
            }).collect::<Vec<_>>();
            self.push_length(size);
            for (ptr, n) in parts {
                if let Some(n) = n { self.dup(ptr, 4); self.push(&n.to_be_bytes()); }
                else { self.push_length(len); self.dup(ptr, 4); self.dup(len, 4); }
                self.op(DUP);
            }
            self.advance(total);
            self.dup(cursor, 32);
            self.dup(len, 32);
            self.round_row(width);
            self.op(ADD);
            self.store(cursor);
            Ok(())
        })?;
        let total = self.bin(HP, SUB, output);
        self.dup(output, 4);
        self.dup(total, 4);
        self.op(op);
        Ok(())
    }
}
