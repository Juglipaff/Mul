use super::*;

fn consumer(rest: &mut Block, id: Local) -> Option<(Slot,Option<[u8;4]>)> {
    let (first,after)=rest.split_first_mut()?;
    if analysis::escapes(after, &[id]) {return None;}
    let value=match first {
        Stmt::Decl {value,..} | Stmt::TupleDecl {value,..} | Stmt::Expr(value) |
        Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) => value,
        _ => return None,
    };
    let input=match &mut value.value {
        Expr::Call {target:Target::Builtin(Builtin::Call),args,..} => {
            if args[..2].iter().any(|arg| references(arg,id)) {return None;}
            &mut args[2]
        }
        _ => value,
    };
    let Expr::Call {target:Target::Encode {slots,selector},args,..}=&input.value else {return None};
    let [Slot::Array(elem,None)]=slots.as_slice() else {return None};
    if !matches!(args[0].value,Expr::Local(k) if k==id) {return None;}
    let result=((**elem).clone(),*selector);
    input.value=Expr::Local(id);
    Some(result)
}

impl Generator<'_> {
    pub(in crate::codegen) fn pack_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block, rest: &[Stmt]) -> Result<bool> {
        let Some((at,args))=body.iter().enumerate().find_map(|(i,s)|match s {
            Stmt::Expr(Value {value:Expr::Call {target:Target::Builtin(Builtin::Push),args,..},..}) => Some((i,args)),
            _ => None,
        }) else {return Ok(false)};
        let Expr::Local(id)=args[0].value else {return Ok(false)};
        let Expr::Call {target:Target::Constructor,args:fields,..}=&args[1].value else {return Ok(false)};
        if references(&args[1],id) {return Ok(false);}
        let mut empty=false;
        for stmt in prefix.iter().rev() {
            match stmt {
                Stmt::Decl {binding,value} if *binding==id => {
                    empty=matches!(&value.value,Expr::Array(xs) if xs.is_empty());
                    break;
                }
                Stmt::Decl {value,..} if expressions::stackable(value) => (),
                _ => break,
            }
        }
        if !empty {return Ok(false);}
        let mut tail=rest.to_vec();
        let Some((elem,selector))=consumer(&mut tail,id) else {return Ok(false)};
        let Slot::Tuple(slots)=&elem else {return Ok(false)};
        let mut resolved=fields.clone();
        for field in &mut resolved { resolve(field,&HashMap::new()); }
        let mut plan=Layout {data:Vec::new(),words:Vec::new()};
        if plan.fields(slots,&resolved,&[]).is_none() || !plan.words.windows(2).all(|w|w[0].0<w[1].0) {
            return Ok(false);
        }
        let mut steps=body.clone();
        steps.remove(at);
        if analysis::escapes(&steps, &[id]) || !heap::heap_neutral(scope,&steps) {return Ok(false);}
        if elem.dynamic() && self.stream_batch(scope,prefix,body,&tail,&plan,selector)? {
            return Ok(true);
        }
        let mark = self.a.checkpoint();
        let width = plan.len()?;
        let (start, count) = self.pack_records(scope, steps, at, plan, width)?;
        let ptr = self.a.pack_payload(start, count, width, elem.dynamic(), selector);
        self.a.release(mark, &[ptr]);
        let mut packed = scope.clone();
        packed.vars.insert(id, ptr);
        self.block(&packed, &tail)?;
        Ok(true)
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
