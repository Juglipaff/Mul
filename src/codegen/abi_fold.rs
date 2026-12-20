use super::*;
use analysis::references;
use crate::{abi::Slot, ir::Builtin};

fn stable(v: &Value) -> bool {
    match &v.value {
        Expr::Constant(_) | Expr::Local(_) => true,
        Expr::Call {target:Target::Builtin(Builtin::CallValue | Builtin::Caller | Builtin::SelfAddress),..} => true,
        Expr::Cast {value,check_width:false} => stable(value),
        _ => false,
    }
}

fn word(n: usize) -> [u8;32] {
    let mut out = [0;32];
    out[24..].copy_from_slice(&(n as u64).to_be_bytes());
    out
}

fn literal(v: &Value) -> Option<&[u8]> {
    if let Expr::Constant(data) = &v.value { Some(data) } else { None }
}

fn number(data: &[u8]) -> Option<usize> {
    if data.len()!=32 || data[..28].iter().any(|&b| b!=0) { return None; }
    Some(u32::from_be_bytes(data[28..].try_into().ok()?) as usize)
}

fn encoding(v: &Value) -> Option<(&[Slot],Option<[u8;4]>,&[Value])> {
    match &v.value {
        Expr::Call {target:Target::Encode {slots,selector},args,checks:Checks::Encoding(flags)}
            if flags.iter().all(|f| *f) => Some((slots,*selector,args)),
        _ => None,
    }
}

pub(super) struct Layout<'a> {
    data: Vec<u8>,
    words: Vec<(usize,&'a Value)>,
}

pub(super) fn layout(v: &Value) -> Option<Layout<'_>> {
    let Expr::Call {target:Target::Encode {slots,selector},args,checks} = &v.value else { return None };
    let flags = match checks { Checks::Encoding(flags) => flags.as_slice(), _ => &[] };
    let mut plan = Layout {data:selector.map(Vec::from).unwrap_or_default(),words:Vec::new()};
    plan.fields(slots,args,flags)?;
    if !plan.words.windows(2).all(|w| w[0].0<w[1].0) { return None; }
    Some(plan)
}

impl<'a> Layout<'a> {
    fn reserve_zeroes(&mut self, count: usize) -> Option<()> {
        const MAX_FOLDED_BYTES: usize = 4 * 1024 * 1024;
        let end = self.data.len().checked_add(count)?;
        if end > MAX_FOLDED_BYTES { return None; }
        self.data.try_reserve(count).ok()?;
        self.data.resize(end, 0);
        Some(())
    }

    fn fields(&mut self, slots: &[Slot], args: &'a [Value], flags: &[bool]) -> Option<()> {
        if slots.len()!=args.len() { return None; }
        for (slot, arg) in slots.iter().zip(args) {
            match slot {
                Slot::Array(..) if !matches!(arg.value, Expr::Array(_)) => return None,
                Slot::Tuple(_) if !matches!(arg.value, Expr::Call { target: Target::Constructor, .. }) => return None,
                _ => (),
            }
        }
        let base=self.data.len();
        let mut head=base;
        self.reserve_zeroes(Slot::size(slots).ok()? as usize)?;
        for (i,(slot,arg)) in slots.iter().zip(args).enumerate() {
            self.field(slot,arg,base,head,flags.get(i)==Some(&true))?;
            head+=slot.head().ok()? as usize;
        }
        Some(())
    }

    fn field(&mut self, slot: &Slot, arg: &'a Value, base: usize, head: usize, proven: bool) -> Option<()> {
        let start=if slot.dynamic() {
            let tail=self.data.len();
            self.data[head..head+32].copy_from_slice(&word(tail-base));
            tail
        } else {head};
        match slot {
            Slot::Bytes | Slot::String => {
                let bytes=literal(arg)?;
                self.reserve_zeroes(32usize.checked_add(bytes.len().checked_next_multiple_of(32)?)?)?;
                self.data[start..start+32].copy_from_slice(&word(bytes.len()));
                self.data[start+32..start+32+bytes.len()].copy_from_slice(bytes);
            }
            Slot::FixedBytes(n) => {
                let bytes=literal(arg)?;
                if bytes.len()!=*n as usize {return None;}
                self.data[start..start+bytes.len()].copy_from_slice(bytes);
            }
            Slot::Tuple(fields) => {
                let Expr::Call {target:Target::Constructor,args,..}=&arg.value else {return None};
                if slot.dynamic() { self.fields(fields,args,&[])?; }
                else {
                    let mut pos=start;
                    for (field,v) in fields.iter().zip(args) {
                        self.field(field,v,start,pos,false)?;
                        pos+=field.head().ok()? as usize;
                    }
                }
            }
            Slot::Array(elem,count) => {
                let Expr::Array(items)=&arg.value else {return None};
                if count.is_some_and(|n| n!=items.len()) {return None;}
                if count.is_none() {
                    self.reserve_zeroes(32)?;
                    self.data[start..start+32].copy_from_slice(&word(items.len()));
                }
                let first=start+if count.is_none() {32} else {0};
                let stride=elem.head().ok()? as usize;
                if slot.dynamic() { self.reserve_zeroes(stride.checked_mul(items.len())?)?; }
                for (i,item) in items.iter().enumerate() {
                    self.field(elem,item,first,first+i*stride,proven)?;
                }
            }
            _ => {
                if !proven && let Slot::Uint(n) | Slot::Int(n)=slot && *n<256 {
                    let bytes=literal(arg)?;
                    let skip=32-(*n as usize/8);
                    let sign=if matches!(slot,Slot::Int(_)) && bytes.get(skip)?&128!=0 {255} else {0};
                    if bytes.get(..skip)?.iter().any(|&x| x!=sign) {return None;}
                }
                if let Some(bytes)=literal(arg) {
                    self.data[start+32-bytes.len()..start+32].copy_from_slice(bytes);
                } else if expressions::stackable(arg) {
                    self.words.push((start,arg));
                } else {return None;}
            }
        }
        Some(())
    }
}

impl Layout<'_> {
    pub(super) fn len(&self) -> Result<u32> {
        Ok(u32::try_from(self.data.len())?)
    }

    pub(super) fn emit(self, genr: &Generator<'_>, scope: &Scope, depth: u32) -> Result<()> {
        let Self {data,words} = self;
        let mut pos = 0;
        for (offset,arg) in words {
            if offset>pos { genr.a.push(&data[pos..offset]); }
            genr.stack(scope,arg,32,depth+offset as u32)?;
            pos = offset+32;
        }
        if pos<data.len() { genr.a.push(&data[pos..]); }
        Ok(())
    }
}

impl Generator<'_> {
    pub(super) fn encoded_exit(&self, v: &Value, op: u8) -> Result<bool> {
        let Some(payload) = layout(v) else { return Ok(false) };
        let len = payload.len()?;
        let size = len.checked_add(4).context("ABI result too large")?;
        self.a.push(&len.to_le_bytes());
        payload.emit(self,&Scope::default(),4)?;
        self.a.pair(0,size,op);
        Ok(true)
    }
}

fn constant_decode(slots: &[Slot], raw: &[u8]) -> Option<Vec<Value>> {
    let mut tail = slots.len()*32;
    let mut out = Vec::new();
    for (i,slot) in slots.iter().enumerate() {
        let head = raw.get(i*32..i*32+32)?;
        let (ty,data) = match slot {
            Slot::Uint(256) => (Ty::Uint,head),
            Slot::Int(256) => (Ty::Sint,head),
            Slot::Bool if number(head)?<=1 => (Ty::Bool,&head[31..]),
            Slot::Address if head[..12]==[0;12] => (Ty::Address,&head[12..]),
            Slot::Bytes | Slot::String if number(head)?==tail => {
                let len = number(raw.get(tail..tail+32)?)?;
                tail+=32;
                let end = tail.checked_add(len)?;
                let bytes = raw.get(tail..end)?;
                tail = tail.checked_add(len.next_multiple_of(32))?;
                if raw.get(end..tail)?.iter().any(|&x| x!=0) { return None; }
                (Ty::Bytes,bytes)
            }
            _ => return None,
        };
        out.push(Value { origin:None,ty,value:Expr::Constant(data.to_vec()) });
    }
    (tail==raw.len()).then_some(out)
}

fn decode(v: &Value, previous: Option<&Stmt>) -> Option<Vec<Value>> {
    let Expr::Call {target:Target::Decode {slots,selector},args,..} = &v.value else { return None };
    let mut input = &args[0];
    if let Expr::Local(id) = &input.value {
        if let Some(Stmt::Decl {binding,value}) = previous {
            if id==binding { input=value; }
        }
    }
    if let Some((schema,prefix,values)) = encoding(input) {
        if schema==slots && prefix==*selector && values.iter().all(stable)
            && schema.iter().all(|s| !matches!(s,Slot::Tuple(_) | Slot::Array(..))) {
            return Some(values.to_vec());
        }
    }
    if let Some(raw) = literal(input) {
        let body = if let Some(sig) = selector { raw.strip_prefix(sig.as_slice())? } else { raw };
        return constant_decode(slots,body);
    }
    if selector.is_none() && matches!(slots.as_slice(),[Slot::Uint(256)] | [Slot::Int(256)]) {
        if let Expr::Cast {value,..} = &input.value {
            if value.ty==v.ty && stable(value) { return Some(vec![(**value).clone()]); }
        }
    }
    None
}

fn projection(v: &Value) -> Option<Value> {
    let Expr::Call {target:Target::Builtin(op @ (Builtin::Len | Builtin::Slice)),args,..} = &v.value else { return None };
    let (slots,selector,inputs) = encoding(&args[0])?;
    if !inputs.iter().all(stable) { return None; }
    let base = if selector.is_some() {4} else {0};
    let mut len = base+32*slots.len();
    for (slot,arg) in slots.iter().zip(inputs) {
        match slot {
            Slot::Bytes | Slot::String => {
                let n = match &arg.value {
                    Expr::Constant(data) => data.len(),
                    Expr::Cast {value,..} => values::width(&value.ty)? as usize,
                    _ => return None,
                };
                len+=32+n.next_multiple_of(32);
            }
            Slot::Tuple(_) | Slot::Array(..) => return None,
            _ => (),
        }
    }
    if *op==Builtin::Len {
        return Some(Value {origin:v.origin.clone(),ty:Ty::Uint,value:Expr::Constant(word(len).to_vec())});
    }
    let start = number(literal(&args[1])?)?.checked_sub(base)?;
    if start%32!=0 || number(literal(&args[2])?)?!=32 { return None; }
    let field = inputs.get(start/32)?;
    if values::width(&field.ty)!=Some(32) { return None; }
    Some(Value {origin:v.origin.clone(),ty:Ty::Bytes,value:Expr::Cast {value:Box::new(field.clone()),check_width:false}})
}

fn substitute(v: &mut Value, replacements: &[(Local,Value)]) {
    match &mut v.value {
        Expr::Local(id) => {
            if let Some((_,value)) = replacements.iter().find(|(key,_)| key==id) { *v=value.clone(); }
        }
        Expr::Binary {left,right,..} => {
            substitute(left,replacements);
            substitute(right,replacements);
        }
        Expr::Cast {value,..} | Expr::Unary {operand:value,..} => substitute(value,replacements),
        _ => (),
    }
}

fn share_record_limit(prefix: &[Stmt], body: &mut [Stmt]) {
    let [Stmt::If { condition, then_body, else_branch: None }, steps @ ..] = body else { return };
    if !matches!(then_body.as_slice(), [Stmt::Break]) || !steps.iter().any(|stmt|
        matches!(stmt, Stmt::Expr(Value { value: Expr::Call {
            target: Target::Builtin(Builtin::Push), args, ..
        }, .. }) if matches!(args[1].value, Expr::Call { target: Target::Constructor, .. }))) {
        return;
    }
    let Expr::Binary { op: Token::EqEq | Token::Ge, right, .. } = &mut condition.value else { return };
    let Some(limit) = analysis::local(right) else { return };
    if right.ty != Ty::Uint { return; }
    let Some((at, source)) = prefix.iter().enumerate().rev().find_map(|(i, stmt)| match stmt {
        Stmt::Decl { binding, value } if *binding == limit => Some((i, analysis::local(value)?)),
        _ => None,
    }) else { return };
    let changed = |v: &Value, write: bool| write && (references(v, source) || references(v, limit));
    if !analysis::any_value(&prefix[at+1..], &changed) && !analysis::any_value(steps, &changed) {
        right.value = Expr::Local(source);
    }
}

fn simplify_block(body: &mut Block) {
    let mut out = Vec::new();
    let mut decoded = Vec::new();
    for mut stmt in std::mem::take(body) {
        match &mut stmt {
            Stmt::Decl {value,..} | Stmt::TupleDecl {value,..} => {
                if let Some(values) = decode(value,out.last()) {
                    let ids = match &stmt {
                        Stmt::Decl {binding,..} => std::slice::from_ref(binding),
                        Stmt::TupleDecl {bindings,..} => bindings.as_slice(),
                        _ => unreachable!(),
                    };
                    decoded = ids.iter().copied().zip(values).collect();
                    for (binding,value) in &decoded {
                        out.push(Stmt::Decl {binding:*binding,value:value.clone()});
                    }
                    continue;
                }
            }
            Stmt::Halt(Some(v)) | Stmt::Revert(Some(v)) => {
                substitute(v,&decoded);
                if let Expr::Call {target:Target::Encode {..},args,..} = &mut v.value {
                    if let Some(Stmt::Decl {binding,value}) = out.last() {
                        if literal(value).is_some() && args.iter().filter(|a| matches!(a.value,Expr::Local(id) if id==*binding)).count()==1 {
                            substitute_direct(args,*binding,value);
                        }
                    }
                }
                if let Some(folded) = projection(v) { *v=folded; }
                if let Some(Layout {data,words}) = layout(v) {
                    if words.is_empty() { v.value=Expr::Constant(data); }
                }
            }
            Stmt::Block(b) => simplify_block(b),
            Stmt::While(b) => {
                share_record_limit(&out, b);
                simplify_block(b);
            }
            Stmt::If {then_body,else_branch,..} => {
                simplify_block(then_body);
                if let Some(Stmt::Block(b)) = else_branch.as_deref_mut() { simplify_block(b); }
            }
            _ => (),
        }
        decoded.clear();
        out.push(stmt);
    }
    *body = out;
}

fn substitute_direct(args: &mut [Value], binding: Local, value: &Value) {
    for arg in args {
        if matches!(arg.value,Expr::Local(id) if id==binding) { *arg=value.clone(); }
    }
}

pub(super) fn simplify(program: &mut Program) {
    specialize(&mut program.body,&program.fields);
    simplify_block(&mut program.body);
    for function in &mut program.functions {
        specialize(&mut function.body,&program.fields);
        simplify_block(&mut function.body);
    }
}

type Fields = HashMap<Ty,Vec<Ty>>;

fn read_constant(slot: &Slot, ty: &Ty, raw: &[u8], fields: &Fields) -> Option<(Value,usize)> {
    let head=raw.get(..32)?;
    let (value,size)=match (slot,ty) {
        (Slot::Tuple(slots),Ty::Struct {..}) => {
            let types=fields.get(ty)?;
            if types.len()!=slots.len() {return None;}
            let (args,n)=read_fields(slots.iter().zip(types),raw,fields)?;
            (Expr::Call {target:Target::Constructor,args,checks:Checks::Proven},n)
        }
        (Slot::Array(elem,count),Ty::Array(inner,_)) => {
            let (n,prefix)=match count {Some(n)=>(*n,0),None=>(number(head)?,32)};
            let stride=elem.head().ok()? as usize;
            if stride==0 || n>(raw.len()-prefix)/stride {return None;}
            let (items,size)=read_fields(std::iter::repeat_n((elem.as_ref(),inner.as_ref()),n),&raw[prefix..],fields)?;
            (Expr::Array(items),size+prefix)
        }
        (Slot::Bytes | Slot::String,Ty::Bytes) => {
            let n=number(head)?;
            let end=32usize.checked_add(n.checked_next_multiple_of(32)?)?;
            if raw.get(32+n..end)?.iter().any(|&b| b!=0) {return None;}
            (Expr::Constant(raw[32..32+n].to_vec()),end)
        }
        (Slot::Uint(bits),Ty::Uint) if head[..32-(*bits/8) as usize].iter().all(|b| *b==0) =>
            (Expr::Constant(head.to_vec()),32),
        (Slot::Int(256),Ty::Sint) => (Expr::Constant(head.to_vec()),32),
        (Slot::Address,Ty::Address) if head[..12]==[0;12] => (Expr::Constant(head[12..].to_vec()),32),
        (Slot::Bool,Ty::Bool) if number(head)?<=1 => (Expr::Constant(head[31..].to_vec()),32),
        _ => return None,
    };
    Some((Value {origin:None,ty:ty.clone(),value},size))
}

fn read_fields<'a>(pairs: impl Iterator<Item=(&'a Slot,&'a Ty)> + Clone, raw: &[u8], fields: &Fields) -> Option<(Vec<Value>,usize)> {
    let mut tail=pairs.clone().try_fold(0usize,|n,(s,_)|n.checked_add(s.head().ok()? as usize))?;
    if tail>raw.len() {return None;}
    let mut head=0;
    let mut values=Vec::new();
    for (slot,ty) in pairs {
        let start=if slot.dynamic() {
            if number(&raw[head..head+32])?!=tail {return None;}
            tail
        } else {head};
        let (item,n)=read_constant(slot,ty,raw.get(start..)?,fields)?;
        if slot.dynamic() {tail+=n;}
        values.push(item);
        head+=slot.head().ok()? as usize;
    }
    Some((values,tail))
}

fn decode_aggregate(v: &Value, known: &HashMap<Local,Value>, fields: &Fields) -> Option<Value> {
    let Expr::Call {target:Target::Decode {slots,selector},args,..}=&v.value else {return None};
    let [slot @ (Slot::Array(..) | Slot::Tuple(_))]=slots.as_slice() else {return None};
    let input=match args[0].value {Expr::Local(id)=>known.get(&id)?, _=>&args[0]};
    let raw=literal(input)?;
    let body=if let Some(sig)=selector {raw.strip_prefix(sig.as_slice())?} else {raw};
    read_aggregate(slot, &v.ty, body, fields)
}

pub(super) fn read_aggregate(slot: &Slot, ty: &Ty, body: &[u8], fields: &Fields) -> Option<Value> {
    let (mut values,n)=read_fields(std::iter::once((slot,ty)),body,fields)?;
    if n!=body.len() {return None;}
    values.pop()
}

fn reusable(v: &Value) -> bool {
    match &v.value {
        Expr::Array(items) | Expr::Call {target:Target::Constructor,args:items,..} => items.iter().all(reusable),
        Expr::Call {target:Target::Builtin(Builtin::Slice),args,..} => args.iter().all(|x|literal(x).is_some()),
        _ => stable(v),
    }
}

fn resolve(v: &mut Value, known: &HashMap<Local,Value>) {
    match &mut v.value {
        Expr::Local(id) => {
            if let Some(source)=known.get(id) { *v=source.clone(); }
        }
        Expr::Array(items) | Expr::Call {target:Target::Constructor,args:items,..} => {
            for item in items {resolve(item,known);}
        }
        Expr::Call {target:Target::Builtin(Builtin::Slice),args,..} if v.ty==Ty::Bytes => {
            if let Some(bytes)=literal(&args[0])
                && let Some(start)=literal(&args[1]).and_then(number)
                && let Some(len)=literal(&args[2]).and_then(number)
                && let Some(part)=bytes.get(start..start+len)
            {v.value=Expr::Constant(part.to_vec());}
        }
        _ => (),
    }
}

fn specialize_value(v: &mut Value, known: &HashMap<Local,Value>) {
    match &mut v.value {
        Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } => {
            use sha3::{Digest, Keccak256};
            specialize_value(&mut args[0], known);
            let input = &args[0];
            let source = analysis::local(input).and_then(|id| known.get(&id)).unwrap_or(input);
            if let Some(bytes) = literal(source) {
                v.value = Expr::Constant(Keccak256::digest(bytes).to_vec());
            }
        }
        Expr::Call {target:Target::Encode {slots,..},..} => {
            if !slots.iter().any(|s|matches!(s,Slot::Array(..)|Slot::Tuple(_))) {return;}
            let mut candidate=v.clone();
            let Expr::Call {args,..}=&mut candidate.value else {unreachable!()};
            for arg in args {resolve(arg,known);}
            if let Some(plan)=layout(&candidate) {
                if plan.words.is_empty() { v.value=Expr::Constant(plan.data); }
                else { *v=candidate; }
            }
        }
        Expr::Call {args,..} | Expr::Array(args) => {
            for arg in args {specialize_value(arg,known);}
        }
        Expr::Cast { value, .. } => {
            specialize_value(value, known);
            if value.ty == Ty::Bytes && values::width(&v.ty) == Some(32)
                && let Expr::Constant(bytes) = &value.value && bytes.len() == 32
            {
                v.value = Expr::Constant(bytes.clone());
            }
        }
        Expr::Unary {operand,..} => specialize_value(operand,known),
        Expr::Binary {left,right,..} => {
            specialize_value(left,known);
            specialize_value(right,known);
        }
        _ => (),
    }
}

fn project_column(body: &mut [Stmt]) {
    let [..,Stmt::Decl {binding,value},Stmt::Halt(Some(out)) | Stmt::Revert(Some(out))]=body else {return};
    let Expr::Array(items)=&value.value else {return};
    let Expr::Field {base,index:field}=&out.value else {return};
    let Expr::Index {base:array,index,check_bounds}=&base.value else {return};
    if !matches!(array.value,Expr::Local(id) if id==*binding) {return;}
    if references(index,*binding) || !items.iter().all(reusable) {return;}
    let Some(column)=items.iter().map(|item| {
        let Expr::Call {target:Target::Constructor,args,..}=&item.value else {return None};
        if !args.iter().all(stable) {return None;}
        args.get(*field).cloned()
    }).collect::<Option<Vec<_>>>() else {return};
    let ty=Ty::Array(Box::new(out.ty.clone()),None);
    value.ty=ty.clone();
    value.value=Expr::Array(column);
    out.value=Expr::Index {base:Box::new(Value {origin:array.origin.clone(),ty,value:Expr::Local(*binding)}),index:index.clone(),check_bounds:*check_bounds};
}

#[path = "batches.rs"]
mod batches;

fn split_literal_exit(body: &mut Block) {
    let [.., Stmt::Decl { binding, value: initial },
        Stmt::If { condition, then_body, else_branch: None }, exit] = body.as_mut_slice()
        else { return };
    let [Stmt::Assign { target, value }] = then_body.as_slice() else { return };
    if initial.ty != Ty::Bytes || literal(initial).is_none() || analysis::local(target) != Some(*binding)
        || references(condition, *binding) || references(value, *binding) { return; }
    let (Stmt::Halt(Some(out)) | Stmt::Revert(Some(out))) = exit else { return };
    let inner = match &out.value {
        Expr::Cast { value, .. } => value.as_ref(),
        _ => &*out,
    };
    if analysis::local(inner) != Some(*binding)
        && !matches!(&inner.value, Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. }
            if analysis::local(&args[0]) == Some(*binding)) { return; }
    let mut changed = exit.clone();
    analysis::values_mut(&mut changed, &mut |v| inline::substitute(v, &[*binding], std::slice::from_ref(value)));
    analysis::values_mut(exit, &mut |v| inline::substitute(v, &[*binding], std::slice::from_ref(initial)));
    then_body[0] = changed;
    body.remove(body.len() - 3);
}

fn specialize(body: &mut Block, fields: &Fields) {
    split_literal_exit(body);
    batches::simplify(body);
    eliminate_size_only_writes(body);
    let mut known=HashMap::new();
    for stmt in body.iter_mut() {
        match stmt {
            Stmt::Decl {binding,value} => {
                if let Some(decoded)=decode_aggregate(value,&known,fields) { *value=decoded; }
                specialize_value(value,&known);
                if reusable(value) {
                    let mut source=value.clone();
                    resolve(&mut source,&known);
                    known.insert(*binding,source);
                }
            }
            Stmt::TupleDecl {value,..} | Stmt::Halt(Some(value)) | Stmt::Revert(Some(value)) =>
                specialize_value(value,&known),
            Stmt::If {then_body,else_branch:None,..} if matches!(then_body.as_slice(),[Stmt::Revert(_)]) => (),
            Stmt::While(inner) | Stmt::Block(inner) => {
                specialize(inner,fields);
                known.clear();
            }
            _ => known.clear(),
        }
    }
    project_column(body);
}

fn narrow(slot: &Slot) -> bool {
    match slot {
        Slot::Tuple(fields) => fields.iter().any(narrow),
        Slot::Array(inner,_) => narrow(inner),
        Slot::Uint(bits) | Slot::Int(bits) => *bits!=256,
        Slot::FixedBytes(_) => true,
        _ => false,
    }
}

fn fold_sizes(v: &mut Value, id: Local, init: &Value) {
    match &mut v.value {
        Expr::Call {target:Target::Builtin(Builtin::Len),args,..} => {
            let mut input=args[0].clone();
            if let Expr::Call {target:Target::Encode {slots,..},args,..}=&mut input.value
                && !slots.iter().any(narrow)
                && matches!(args.as_slice(),[Value {value:Expr::Local(k),..}] if *k==id)
            {
                args[0]=init.clone();
                if let Some(plan)=layout(&input) {
                    v.value=Expr::Constant(word(plan.data.len()).to_vec());
                }
            }
        }
        Expr::Binary {left,right,..} => {
            fold_sizes(left,id,init);
            fold_sizes(right,id,init);
        }
        _ => (),
    }
}

fn eliminate_size_only_writes(body: &mut Block) {
    for i in 0..body.len() {
        let (prefix,tail)=body.split_at_mut(i+1);
        let Some(Stmt::Decl {binding,value})=prefix.last() else {continue};
        let Expr::Array(items)=&value.value else {continue};
        if items.is_empty() || !items.iter().all(reusable) {continue;}
        let id=*binding;
        let mut changes=Vec::new();
        let mut escaped=false;
        for (j,stmt) in tail.iter_mut().enumerate() {
            if let Stmt::While(inner)=stmt {
                let mut next=Vec::new();
                let mut writes=false;
                for mut step in inner.clone() {
                    if let Stmt::Assign {target,value:rhs}=&step
                        && let Expr::Field {base,..}=&target.value
                        && let Expr::Index {base,index,..}=&base.value
                        && matches!(base.value,Expr::Local(k) if k==id)
                        && literal(index).and_then(number).is_some_and(|k|k<items.len())
                        && values::width(&target.ty).is_some() && stable(rhs)
                    {
                        writes=true;
                        continue;
                    }
                    analysis::values_mut(&mut step,&mut |v| {
                        fold_sizes(v,id,value);
                        escaped|=references(v,id);
                    });
                    next.push(step);
                }
                if writes {changes.push((j,next));}
            } else {
                analysis::values_mut(stmt,&mut |v|escaped|=references(v,id));
            }
            if escaped {break;}
        }
        if !escaped {
            for (j,next) in changes {tail[j]=Stmt::While(next);}
        }
    }
}

#[path = "packing.rs"]
mod packing;

enum BatchExit<'a> {
    Bytes(u8),
    Digest,
    Forward(&'a [u8], &'a [u8]),
    Snapshot(&'a [u8]),
}

struct SliceBatch<'a> {
    data: &'a [u8],
    count: u32,
    divisor: u32,
    first: u32,
    last: u32,
    start: u32,
    growing: bool,
    exit: BatchExit<'a>,
}

fn operands(v: &Value, token: Token) -> Option<(&Value, &Value)> {
    let Expr::Binary { op, left, right, .. } = &v.value else { return None };
    (*op == token).then_some((left, right))
}

fn small(v: &Value) -> Option<u32> {
    number(literal(v)?).map(|n| n as u32)
}

pub(super) fn input_byte(v: &Value) -> Option<u32> {
    let (input, mask) = operands(v, Token::BitAnd)?;
    if small(mask)? != 255 { return None; }
    let (input, shift) = match operands(input, Token::Shr) {
        Some((word, amount)) => (word, small(amount)?),
        None => (input, 0),
    };
    if shift > 248 || shift % 8 != 0 || input.ty != Ty::Uint { return None; }
    matches!(input.value, Expr::Call { target: Target::Builtin(Builtin::CallValue), .. })
        .then_some(31 - shift/8)
}

struct IndexedRows<'a> {
    seed: &'a Value,
    lane: u32,
    tails: Vec<&'a [u8]>,
    hash: bool,
    exit: EmptyRowExit<'a>,
}

impl<'a> IndexedRows<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        use analysis::local;
        let exit = empty_row_exit(body)?;
        let [prefix @ .., Stmt::While(steps), terminal] = body else { return None };
        let counted = mutation::Counted::parse(steps)?;
        let [Stmt::Decl { binding: key, value }, Stmt::Expr(push)] = counted.steps else { return None };
        let Expr::Call { target: Target::Builtin(Builtin::Push), args, .. } = &push.value else { return None };
        let rows = local(&args[0])?;
        let Expr::Call { target: Target::Constructor, args, .. } = &args[1].value else { return None };
        let [serial, bytes] = args.as_slice() else { return None };
        let (pool, start, length) = byte_slice(bytes)?;
        let (index, divisor) = operands(value, Token::Percent)?;
        let init = |id| prefix.iter().find_map(|s| match s {
            Stmt::Decl { binding, value } if *binding == id => Some(value),
            _ => None,
        });
        let seed_id = |v: &Value| {
            let (a, b) = operands(v, Token::Plus)?;
            if local(a)? == counted.id { local(b) }
            else if local(b)? == counted.id { local(a) }
            else { None }
        };
        let id = seed_id(index)?;
        if seed_id(serial)? != id || serial.ty != Ty::Uint { return None; }
        let seed = init(id)?;
        let (source, shift) = operands(seed, Token::Shr)?;
        if !matches!(source.value, Expr::Call { target: Target::Builtin(Builtin::CallValue), .. })
            || !(1..=255).contains(&small(shift)?) { return None; }
        let array = |v: &Value| {
            let Expr::Array(items) = &init(local(v)?)?.value else { return None };
            Some(items.as_slice())
        };
        let column = |v: &Value| {
            let Expr::Index { base, index, .. } = &v.value else { return None };
            if local(index)? != *key { return None; }
            array(base)
        };
        let (starts, widths) = (column(start)?, column(length)?);
        let n = match &divisor.value {
            Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } => array(&args[0])?.len(),
            _ => number(literal(divisor)?)?,
        };
        if !(1..=32).contains(&n) || widths.len() != n || starts.len() != n { return None; }
        let bank = literal(init(pool)?)?;
        let mut tails = Vec::new();
        let mut total = 0usize;
        for (start, width) in starts.iter().zip(widths) {
            let pos = number(literal(start)?)?;
            let len = number(literal(width)?)?;
            let slice = bank.get(pos..pos.checked_add(len)?)?;
            total += 64 + len.next_multiple_of(32);
            if total > 4096 { return None; }
            tails.push(slice);
        }
        let (Stmt::Halt(Some(out)) | Stmt::Revert(Some(out))) = terminal else { return None };
        let hash = out.ty == Ty::Uint;
        let encoded = if let Expr::Cast { value, .. } = &out.value {
            let Expr::Call { args, .. } = &value.value else { return None };
            &args[0]
        } else { out };
        let Expr::Call { target: Target::Encode { slots, .. }, args, .. } = &encoded.value else { return None };
        let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
        if local(&args[0])? != rows || !matches!(&**elem, Slot::Tuple(fields)
            if matches!(&**fields, [Slot::Uint(256), Slot::Bytes])) { return None; }
        Some(Self { seed, lane: input_byte(exit.initializer)?, tails, hash, exit })
    }

    fn emit(&self, g: &Generator<'_>) -> Result<()> {
        let a = &g.a;
        let live = a.label();
        a.op(CALLVALUE);
        a.pair(self.lane, 1, DUP);
        a.branch_top(live);
        a.push(&self.exit.bytes);
        a.pair(32, self.exit.bytes.len() as u32, self.exit.op);
        a.mark(live);
        let (count, first, end, current, offset, table) = (32, 64, 96, 128, 160, 192);
        a.push(&[0; 31]);
        a.pair(self.lane, 1, DUP);
        g.stack(&Scope::default(), self.seed, 32, first)?;
        a.pair(count, 64, DUP);
        a.op(ADD);
        a.dup(first, 32);
        a.dup(count, 32);
        a.push_word(32);
        a.op(MUL);
        let mut data = Vec::new();
        let n = self.tails.len() as u32;
        let payload = table + 16 * n;
        for bytes in &self.tails {
            let size = 64 + bytes.len().next_multiple_of(32);
            let pos = data.len();
            a.push(&((size + 32) as u64).to_be_bytes());
            a.push(&(payload + pos as u32 + 24).to_be_bytes());
            a.push(&(size as u32 - 24).to_be_bytes());
            data.extend(word(64));
            data.extend(word(bytes.len()));
            data.extend_from_slice(bytes);
            data.resize(pos + size, 0);
        }
        a.push(&data);
        let base = payload + data.len() as u32;
        a.push(&[0; 4]);
        a.push_word(32);
        a.dup(count, 32);
        let lookup = |at: u32| {
            a.push_word(n);
            a.op(MOD);
            a.push(&lanes([0, 0, 0, 0, 0, 0, 16, 0]));
            a.op(MUL);
            a.push(&lanes([0, 0, 0, 0, 0, 0, table + at, 8]));
            a.op(ADD);
            a.op(DUP);
        };
        let offsets = a.label();
        a.mark(offsets);
        a.dup(current, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(current, 32, SWAP);
        lookup(0);
        a.dup(offset, 32);
        a.op(ADD);
        a.pair(offset, 32, SWAP);
        a.pair(end, 64, DUP);
        a.op(GT);
        a.branch_top(offsets);
        let rows = a.label();
        a.mark(rows);
        a.dup(first, 32);
        a.push_word(1);
        a.op(ADD);
        a.pair(first, 32, SWAP);
        a.dup(first, 32);
        a.push_word(1);
        a.op(SUB);
        lookup(8);
        a.op(DUP);
        a.pair(first, 64, DUP);
        a.op(LT);
        a.branch_top(rows);
        a.dup(offset, 32);
        a.push_word(64);
        a.op(ADD);
        a.pair(offset, 32, SWAP);
        if self.hash {
            a.push(&(base + 4).to_be_bytes());
            a.dup(offset, 4);
            a.op(SHA3);
            a.pair(0, 32, SWAP);
            a.pair(0, 32, self.exit.op);
        } else {
            BatchExit::framed(a, base, offset, self.exit.op);
        }
        Ok(())
    }
}

pub(super) struct EmptyRowExit<'a> {
    pub count: Local,
    pub initializer: &'a Value,
    pub index: Local,
    pub bytes: Vec<u8>,
    pub op: u8,
}

pub(super) fn empty_row_exit(body: &[Stmt]) -> Option<EmptyRowExit<'_>> {
    use sha3::{Digest, Keccak256};
    let [prefix @ .., Stmt::While(steps), exit] = body else { return None };
    let counted = mutation::Counted::parse(steps)?;
    let count = analysis::local(counted.limit)?;
    let (out, op) = match exit {
        Stmt::Halt(Some(v)) => (v, RETURN),
        Stmt::Revert(Some(v)) => (v, REVERT),
        _ => return None,
    };
    let (encoded, hash) = match &out.value {
        Expr::Cast { value, .. } if out.ty == Ty::Uint => {
            let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &value.value
                else { return None };
            (&args[0], true)
        }
        _ => (out, false),
    };
    let Expr::Call { target: Target::Encode { slots, selector: None }, args, .. } = &encoded.value
        else { return None };
    let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
    if !matches!(elem.as_ref(), Slot::Tuple(_)) { return None; }
    let rows = analysis::local(&args[0])?;
    let mut indexed = false;
    for step in counted.steps {
        match step {
            Stmt::Decl { .. } => (),
            Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Push), args, .. }, .. })
                if analysis::local(&args[0]) == Some(rows) => {
                    analysis::visit(&args[1], &mut |expr| indexed |= matches!(expr, Expr::Index { .. }));
                }
            _ => return None,
        }
    }
    if !indexed { return None; }
    let pure = std::collections::HashSet::new();
    for stmt in prefix {
        let Stmt::Decl { value, .. } = stmt else { return None };
        if !analysis::discardable(value, &pure) { return None; }
    }
    let init = |id| prefix.iter().find_map(|stmt| match stmt {
        Stmt::Decl { binding, value } if *binding == id => Some(value),
        _ => None,
    });
    let initializer = init(count)?;
    input_byte(initializer)?;
    if small(init(counted.id)?)? != 0
        || !matches!(&init(rows)?.value, Expr::Array(items) if items.is_empty()) { return None; }
    let wire = [word(32), word(0)].concat();
    let bytes = if hash {
        Keccak256::digest(wire).to_vec()
    } else {
        [(wire.len() as u32).to_le_bytes().to_vec(), wire].concat()
    };
    Some(EmptyRowExit { count, initializer, index: counted.id, bytes, op })
}

fn paired_encoding(v: &Value, id: Local) -> Option<&[Slot]> {
    let Expr::Call { target: Target::Encode { slots, selector: None }, args, .. } = &v.value else { return None };
    let [Slot::Array(elem, None)] = slots.as_slice() else { return None };
    let Slot::Tuple(fields) = elem.as_ref() else { return None };
    if analysis::local(&args[0])? != id || !matches!(&**fields,
        [Slot::Bytes, Slot::Uint(8..=256), Slot::Bytes]) { return None; }
    Some(slots)
}

impl<'a> BatchExit<'a> {
    fn parse(tail: &'a [Stmt], id: Local) -> Option<Self> {
        use analysis::local;
        match tail {
            [Stmt::Halt(Some(v))] if paired_encoding(v, id).is_some() => Some(Self::Bytes(RETURN)),
            [Stmt::Revert(Some(v))] if paired_encoding(v, id).is_some() => Some(Self::Bytes(REVERT)),
            [Stmt::Halt(Some(Value { value: Expr::Cast { value, .. }, ty: Ty::Uint, .. }))] => {
                let Expr::Call { target: Target::Builtin(Builtin::Keccak), args, .. } = &value.value else { return None };
                paired_encoding(&args[0], id)?;
                Some(Self::Digest)
            }
            [Stmt::TupleDecl { bindings, value }, guard, Stmt::Halt(Some(reply))] => {
                let [ok, bytes] = bindings.as_slice() else { return None };
                let Expr::Call { target: Target::Builtin(Builtin::Call), args, .. } = &value.value else { return None };
                if !external::failure_guard(guard, *ok) || local(reply)? != *bytes { return None; }
                paired_encoding(&args[2], id)?;
                Some(Self::Forward(literal(&args[0])?, literal(&args[1])?))
            }
            [Stmt::Decl { binding, value }, Stmt::Halt(Some(v))]
                if local(v) == Some(*binding) && paired_encoding(value, id).is_some() => Some(Self::Bytes(RETURN)),
            [Stmt::Decl { binding, value }, Stmt::If { condition, then_body, else_branch: None }, Stmt::Revert(_)] => {
                let (len, zero) = operands(condition, Token::Gt)?;
                let Expr::Call { target: Target::Builtin(Builtin::Len), args, .. } = &len.value else { return None };
                let [Stmt::Halt(Some(out))] = then_body.as_slice() else { return None };
                let slots = paired_encoding(value, id)?;
                if local(&args[0])? != *binding || small(zero)? != 0 { return None; }
                if local(out) != Some(*binding) && paired_encoding(out, id)? != slots { return None; }
                Some(Self::Bytes(RETURN))
            }
            [Stmt::Decl { binding, value: prior }, Stmt::Assign { target, value }, Stmt::Halt(Some(v))] => {
                let Expr::Field { base, index: 1 } = &target.value else { return None };
                let Expr::Index { base, index, .. } = &base.value else { return None };
                let Expr::Call { target: Target::Builtin(Builtin::Concat), args, .. } = &v.value else { return None };
                if local(base)? != id || small(index)? != 0 || small(value)? > 255
                    || local(&args[0])? != *binding || paired_encoding(prior, id)? != paired_encoding(&args[1], id)?
                { return None; }
                Some(Self::Snapshot(literal(value)?))
            }
            _ => None,
        }
    }
}

fn batch_iteration(steps: &[Stmt], index: Local) -> Option<(u32, Local, &Stmt)> {
    use analysis::local;
    let (guard, alias, push) = match steps {
        [push] => return Some((1, index, push)),
        [Stmt::Decl { binding, value }, push] if local(value) == Some(index) => return Some((1, *binding, push)),
        [Stmt::If { condition, then_body, else_branch: None }, decl, push]
            if matches!(then_body.as_slice(), [Stmt::Continue]) =>
            (operands(condition, Token::NotEq)?, decl, push),
        [decl, Stmt::If { condition, then_body, else_branch: None }] => {
            let [push] = then_body.as_slice() else { return None };
            (operands(condition, Token::EqEq)?, decl, push)
        }
        _ => return None,
    };
    let Stmt::Decl { binding, value } = alias else { return None };
    let (i, factor) = operands(value, Token::Slash)?;
    let divisor = small(factor)?;
    let (key, mask) = operands(guard.0, Token::BitAnd)?;
    if !divisor.is_power_of_two() || local(i)? != index || local(key)? != index
        || small(mask)? != divisor - 1 || small(guard.1)? != 0 { return None; }
    Some((divisor, *binding, push))
}

fn byte_slice(v: &Value) -> Option<(Local, &Value, &Value)> {
    let Expr::Call { target: Target::Builtin(Builtin::Slice), args, .. } = &v.value else { return None };
    if v.ty != Ty::Bytes { return None; }
    Some((analysis::local(&args[0])?, &args[1], &args[2]))
}

impl<'a> SliceBatch<'a> {
    fn parse(body: &'a [Stmt]) -> Option<Self> {
        use analysis::local;
        let at = body.iter().position(|s| matches!(s, Stmt::While(_)))?;
        let (prefix, rest) = body.split_at(at);
        let [Stmt::While(steps), tail @ ..] = rest else { return None };
        let [Stmt::If { condition, then_body, else_branch: None }, Stmt::Assign { target, value }, steps @ ..] =
            steps.as_slice() else { return None };
        let (i, n) = operands(condition, Token::EqEq)?;
        let (prev, one) = operands(value, Token::Plus)?;
        let (index, limit) = (local(i)?, local(n)?);
        if i.ty != Ty::Uint || !matches!(then_body.as_slice(), [Stmt::Break])
            || local(target)? != index || local(prev)? != index || small(one)? != 1 { return None; }
        let (stride, key, push) = batch_iteration(steps, index)?;
        let Stmt::Expr(Value { value: Expr::Call { target: Target::Builtin(Builtin::Push), args, .. }, .. }) = push
            else { return None };
        let rows = local(&args[0])?;
        let Expr::Call { target: Target::Constructor, args, .. } = &args[1].value else { return None };
        let [left, serial, right] = args.as_slice() else { return None };
        let (pool, pos, len) = byte_slice(left)?;
        let (other, start, end) = byte_slice(right)?;
        let serial = if let Some((v, mask)) = operands(serial, Token::BitAnd) {
            if small(mask)? & 255 != 255 { return None; }
            v
        } else { serial };
        if pool != other || local(pos)? != key || local(serial)? != key { return None; }
        let (base, growing) = match operands(end, Token::Plus) {
            Some((b, k)) if local(k) == Some(key) => (b, true),
            Some((k, b)) if local(k) == Some(key) => (b, true),
            None => (end, false),
            _ => return None,
        };
        let mut params = HashMap::new();
        let mut source = None;
        let mut count_source = limit;
        let mut divisor = stride;
        for stmt in prefix {
            let Stmt::Decl { binding, value } = stmt else { return None };
            if *binding == rows {
                if !matches!(&value.value, Expr::Array(items) if items.is_empty()) { return None; }
            } else if *binding == pool {
                source = Some(literal(value)?);
            } else if *binding == index {
                if small(value)? != 0 { return None; }
            } else if let Some(byte) = input_byte(value) {
                params.insert(*binding, byte);
            } else if let Some(alias) = local(value) {
                params.insert(*binding, *params.get(&alias)?);
            } else if *binding == limit {
                let (count, scale) = operands(value, Token::Star)?;
                if small(scale)? != stride { return None; }
                count_source = local(count)?;
                divisor = 1;
            } else { return None; }
        }
        let data = source?;
        let start = small(start)?;
        if data.is_empty() || data.len() > 65535 || start as usize > data.len() { return None; }
        Some(Self { data, count: *params.get(&count_source)?, divisor, first: *params.get(&local(len)?)?,
            last: *params.get(&local(base)?)?, start, growing, exit: BatchExit::parse(tail, rows)? })
    }
}

fn lanes(parts: [u32; 8]) -> [u8; 32] {
    let mut word = [0; 32];
    for (dst, lane) in word.chunks_exact_mut(4).zip(parts) {
        dst.copy_from_slice(&lane.to_be_bytes());
    }
    word
}

impl BatchExit<'_> {
    fn empty(&self, a: &Asm, base: u32) {
        match self {
            Self::Snapshot(_) => a.pair(0, 0, REVERT),
            Self::Bytes(op) => {
                a.push(&64u32.to_le_bytes());
                a.push_word(32);
                a.push_word(0);
                a.pair(base, 68, *op);
            }
            Self::Digest => {
                a.push_word(32);
                a.push_word(0);
                a.pair(base, 64, SHA3);
                a.pair(base + 64, 32, RETURN);
            }
            Self::Forward(to, amount) => {
                a.push(&[0;4]);
                a.push_word(32);
                a.push_word(0);
                a.push(to);
                a.push_parts(amount, &64u32.to_be_bytes());
                a.op(CALL);
                a.require_top();
                a.pair(28, 4, SWAP);
                Self::framed(a, base, 0, RETURN);
            }
        }
    }

    fn framed(a: &Asm, base: u32, len: Reg, op: u8) {
        a.push_prefix(len);
        a.pair(base, 4, SWAP);
        a.dup(len, 32);
        a.push_word(4);
        a.op(ADD);
        a.pair(len, 32, SWAP);
        a.push(&base.to_be_bytes());
        a.dup(len, 4);
        a.op(op);
    }

    fn finish(&self, a: &Asm, base: u32, len: Reg, table_size: Reg) {
        let payload = base + 4;
        match self {
            Self::Bytes(op) => Self::framed(a, base, len, *op),
            Self::Digest => {
                a.push(&payload.to_be_bytes());
                a.dup(len, 4);
                a.op(SHA3);
                a.pair(0, 32, SWAP);
                a.pair(0, 32, RETURN);
            }
            Self::Forward(to, amount) => {
                a.push(to);
                a.push(amount);
                a.dup(len, 4);
                a.op(CALL);
                a.require_top();
                a.pair(len + 28, 4, SWAP);
                Self::framed(a, base, len, RETURN);
            }
            Self::Snapshot(value) => {
                a.push(&(payload + 32).to_be_bytes());
                a.dup(len, 4);
                a.op(DUP);
                a.dup(len, 32);
                a.dup(table_size, 32);
                a.op(ADD);
                a.push_word(payload + 128);
                a.op(ADD);
                a.pair(0, 32, SWAP);
                a.push(value);
                a.dup(0, 4);
                a.push(&32u32.to_be_bytes());
                a.op(SWAP);
                a.dup(len, 32);
                a.push_word(2);
                a.op(MUL);
                a.push_word(64);
                a.op(ADD);
                a.pair(len, 32, SWAP);
                Self::framed(a, base, len, RETURN);
            }
        }
    }
}

impl SliceBatch<'_> {
    fn short_tails(&self, a: &Asm, count: Reg, left: Reg, right: Reg, batch: Label) {
        if !self.growing || self.data.len() < self.start as usize + 64 { return; }
        a.dup(count, 32);
        a.push_word(1);
        a.op(GT);
        a.branch_top(batch);
        a.dup(left, 32);
        a.push_word(1);
        a.op(SUB);
        a.push_word(31);
        a.op(GT);
        a.branch_top(batch);
        a.dup(right, 32);
        a.push_word(63);
        a.op(GT);
        a.branch_top(batch);
        let last = right + 32;
        let pad = last + 32;
        let fill = pad + 32;
        let base = fill + 32;
        a.dup(right, 32);
        a.push_word(1);
        a.op(ADD);
        a.push_word(60);
        a.dup(left, 32);
        a.op(SUB);
        let short = a.label();
        a.dup(right, 32);
        a.push_word(32);
        a.op(LT);
        a.branch_top(short);
        for padded in [64, 32] {
            if padded == 32 { a.mark(short); }
            a.push_word(padded);
            a.dup(last, 32);
            a.op(SUB);
            let size = 288 + padded;
            let output = if matches!(self.exit, BatchExit::Snapshot(_)) { size * 2 } else { size };
            a.push(&output.to_le_bytes());
            for n in [32, 1, 32, 96, 1, 160] { a.push_word(n); }
            a.dup(left, 32);
            a.push(&65u32.to_be_bytes());
            a.dup(left, 4);
            a.op(DUP);
            a.dup(pad, 8);
            a.op(DUP);
            a.dup(last, 4);
            a.push(&(64 + self.start).to_be_bytes());
            a.dup(last, 4);
            a.op(DUP);
            a.dup(fill, 8);
            a.op(DUP);
            match self.exit {
                BatchExit::Bytes(op) => a.pair(base, size + 4, op),
                BatchExit::Digest => {
                    a.pair(base + 4, size, SHA3);
                    a.pair(base + 4 + size, 32, RETURN);
                }
                BatchExit::Forward(to, amount) => {
                    a.push(to);
                    a.push_parts(amount, &size.to_be_bytes());
                    a.op(CALL);
                    a.require_top();
                    a.pair(28, 4, SWAP);
                    BatchExit::framed(a, base, 0, RETURN);
                }
                BatchExit::Snapshot(value) => {
                    a.pair(base + 4, size, DUP);
                    a.push(value);
                    a.pair(base + 4 + size + 128, 32, SWAP);
                    a.pair(base, output + 4, RETURN);
                }
            }
        }
    }

    fn vector_offsets(&self, a: &Asm, offset: Reg, count: Reg, table_size: Reg) {
        let step = u32::from(self.growing);
        let state = offset - 32;
        let next = a.label();
        a.push(&[0; 24]);
        a.dup(count, 2);
        a.push(&[0; 26]);
        a.dup(table_size + 32, 4);
        a.dup(table_size, 4);
        a.push(&[0; 28]);
        a.push(&[0; 4]);
        a.push_word(32);
        a.dup(count, 32);
        a.mark(next);
        a.dup(state, 32);
        a.push(&lanes([248 << 16, 0, 0, 0, 0, 0, 0, 8 * step]));
        a.op(ADD);
        a.pair(state, 32, SWAP);
        a.push(&lanes([1; 8]));
        a.op(MUL);
        if self.growing {
            a.push(&lanes([7, 6, 5, 4, 3, 2, 1, 0]));
            a.op(ADD);
        }
        a.push(&lanes([0xffe0; 8]));
        a.op(AND);
        a.push(&[0; 28]);
        a.pair(offset, 4, DUP);
        a.op(ADD);
        a.push(&lanes([1; 8]));
        a.op(MUL);
        a.pair(offset, 32, SWAP);
        a.push_word(224);
        a.op(SHR);
        for i in (1..8).rev() {
            a.push(&[0; 28]);
            a.pair(offset + i * 4, 4, DUP);
        }
        a.pair(state + 1, 1, DUP);
        a.branch_top(next);
    }

    fn emit_offsets(a: &Asm, offset: Reg) {
        let width_increment = offset - 28;
        let remaining = offset + 7;
        let offsets = a.label();
        a.mark(offsets);
        a.pair(width_increment, 32, DUP);
        a.push_parts(&[0xff;28], &0xffe0u32.to_be_bytes());
        a.op(AND);
        a.dup(offset, 32);
        a.op(ADD);
        a.pair(offset, 32, SWAP);
        a.push_word(u32::MAX);
        a.op(AND);
        a.pair(remaining, 1, DUP);
        a.branch_top(offsets);
    }

    fn emit_rows(&self, a: &Asm, row_head: Reg, pad: Reg, empty_left: bool) {
        let step = u32::from(self.growing);
        let ranges = row_head + 64;
        let remaining = ranges + 29;
        let next_row = (255 << 16) | 1;
        let rows = a.label();
        a.mark(rows);
        a.push_word(96);
        a.dup(ranges, 32);
        a.push(&lanes([1, 0, step, 0, step, 0, 31 * step, next_row]));
        a.op(ADD);
        if self.growing {
            a.push_parts(&[0xff;24], &[0,0,0,31,255,255,255,255]);
            a.op(AND);
        }
        a.pair(ranges, 32, SWAP);
        a.push_word(255);
        a.op(AND);
        if empty_left {
            a.push_word(128);
            a.push(&[0;60]);
        } else {
            a.pair(row_head, 72, DUP);
            a.op(DUP);
            a.dup(pad, 8);
            a.op(DUP);
        }
        a.pair(ranges + 8, 12, DUP);
        a.op(DUP);
        a.pair(ranges + 20, 8, DUP);
        a.op(DUP);
        a.pair(remaining, 1, DUP);
        a.branch_top(rows);
    }

    fn emit(&self, a: &Asm) {
        let input = 64 + self.data.len() as u32;
        let count = input + 32;
        let left = count + 32;
        let right = left + 32;
        let second = right + 32;
        let pad = second + 64;
        let right_pad = pad + 32;
        let row_head = right_pad + 32;
        let ranges = row_head + 64;
        let table_size = ranges + 32;
        let snapshot = matches!(self.exit, BatchExit::Snapshot(_));
        let copy_length = table_size + 64;
        let offset = table_size + 151 + 32 * u32::from(snapshot);
        let base = offset + 32;
        let byte = |index| {
            a.push(&[0; 31]);
            a.pair(input + index, 1, DUP);
        };
        a.push(&[0;64]);
        a.push(self.data);
        a.op(CALLVALUE);
        byte(self.count);
        if self.divisor != 1 {
            a.push_word(self.divisor);
            a.op(DIV);
        }
        let start = a.label();
        a.dup(count, 1);
        a.branch_top(start);
        self.exit.empty(a, left);
        a.mark(start);
        byte(self.first);
        byte(self.last);
        let batch = a.label();
        self.short_tails(a, count, left, right, batch);
        a.mark(batch);
        let regular = a.label();
        let prepared = a.label();
        a.dup(left, 1);
        a.branch_top(regular);
        if self.data.len() < 255 {
            a.dup(count, 32);
            a.push_word(self.data.len() as u32 + 1);
            a.op(LT);
            a.require_top();
        }
        a.push_word(128);
        a.push_word(0);
        a.push_word(28);
        a.jump(prepared);
        a.mark(regular);
        a.pair(count, 64, DUP);
        a.op(ADD);
        a.push_word(self.data.len() as u32 + 1);
        a.op(LT);
        a.require_top();
        a.dup(left, 32);
        a.push_word(159);
        a.op(ADD);
        a.push_word(0xffe0);
        a.op(AND);
        a.dup(left, 32);
        a.push_word(0);
        a.dup(left, 32);
        a.op(SUB);
        a.push_word(31);
        a.op(AND);
        a.push_word(28);
        a.op(ADD);
        a.mark(prepared);
        if self.growing {
            a.dup(right, 32);
            a.dup(count, 32);
            a.op(ADD);
        } else {
            a.dup(right, 32);
        }
        a.push_word(self.data.len() as u32 + 1 - self.start);
        a.op(LT);
        a.require_top();
        a.push_word(0);
        a.dup(right, 32);
        a.op(SUB);
        a.push_word(31);
        a.op(AND);
        a.pair(second, 64, DUP);
        a.push(&64u32.to_be_bytes());
        a.dup(left, 4);
        a.dup(right, 4);
        a.push(&(64 + self.start).to_be_bytes());
        a.dup(right, 4);
        a.dup(right_pad, 8);
        a.push(&[0]);
        a.dup(count, 1);
        a.push(&[0,1]);
        a.dup(count, 32);
        a.push_word(32);
        a.op(MUL);
        let step = u32::from(self.growing);
        a.pair(right, 64, DUP);
        a.op(ADD);
        a.push_word(63 + step);
        a.op(ADD);
        let width = table_size + 32;
        let scalar = a.label();
        let rows = a.label();
        if snapshot {
            a.push_word(32);
        }
        a.dup(count, 32);
        a.push_word(7);
        a.op(AND);
        a.branch_top(scalar);
        self.vector_offsets(a, offset, count, table_size);
        a.jump(rows);
        a.mark(scalar);
        a.push(&lanes([step, 255, 0, 0, 0, 0, 0, 0])[..28]);
        a.dup(width, 4);
        a.dup(count, 4);
        a.push(&[0; 20]);
        a.dup(table_size, 4);
        a.push(&[0; 32]);
        a.push_word(32);
        a.dup(count, 32);
        Self::emit_offsets(a, offset - 28);
        a.mark(rows);
        let nonempty = a.label();
        let done = a.label();
        a.dup(left, 1);
        a.branch_top(nonempty);
        self.emit_rows(a, row_head, pad, true);
        a.jump(done);
        a.mark(nonempty);
        self.emit_rows(a, row_head, pad, false);
        a.mark(done);
        a.push(&[0;28]);
        a.pair(offset, 4, DUP);
        let length = if snapshot { copy_length } else { count };
        a.push_word(if snapshot { 32 } else { 64 });
        a.op(ADD);
        a.pair(length, 32, SWAP);
        if matches!(self.exit, BatchExit::Forward(..)) {
            a.dup(count, 32);
            a.push_word(base + 4);
            a.op(ADD);
            a.pair(0, 32, SWAP);
            a.dup(0, 4);
            a.push(&64u32.to_be_bytes());
            a.op(POP);
        }
        self.exit.finish(a, base, length, table_size);
    }
}

impl Generator<'_> {
    pub(super) fn indexed_rows(&self, body: &[Stmt]) -> Result<bool> {
        let Some(plan) = IndexedRows::parse(body) else { return Ok(false) };
        plan.emit(self)?;
        Ok(true)
    }

    pub(super) fn paired_slices(&self, body: &[Stmt]) -> bool {
        let Some(batch) = SliceBatch::parse(body) else { return false };
        batch.emit(&self.a);
        true
    }
}
