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
        out.push(Value { ty,value:Expr::Constant(data.to_vec()) });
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
        return Some(Value {ty:Ty::Uint,value:Expr::Constant(word(len).to_vec())});
    }
    let start = number(literal(&args[1])?)?.checked_sub(base)?;
    if start%32!=0 || number(literal(&args[2])?)?!=32 { return None; }
    let field = inputs.get(start/32)?;
    if values::width(&field.ty)!=Some(32) { return None; }
    Some(Value {ty:Ty::Bytes,value:Expr::Cast {value:Box::new(field.clone()),check_width:false}})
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
            Stmt::Block(b) | Stmt::While(b) => simplify_block(b),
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
            let end=32+n.next_multiple_of(32);
            if raw.get(32+n..end)?.iter().any(|&b| b!=0) {return None;}
            (Expr::Constant(raw[32..32+n].to_vec()),end)
        }
        (Slot::Uint(256),Ty::Uint) | (Slot::Int(256),Ty::Sint) => (Expr::Constant(head.to_vec()),32),
        (Slot::Address,Ty::Address) if head[..12]==[0;12] => (Expr::Constant(head[12..].to_vec()),32),
        (Slot::Bool,Ty::Bool) if number(head)?<=1 => (Expr::Constant(head[31..].to_vec()),32),
        _ => return None,
    };
    Some((Value {ty:ty.clone(),value},size))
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
    let (mut values,n)=read_fields(std::iter::once((slot,&v.ty)),body,fields)?;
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
        Expr::Cast {value,..} | Expr::Unary {operand:value,..} => specialize_value(value,known),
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
    *value=Value {ty:ty.clone(),value:Expr::Array(column)};
    out.value=Expr::Index {base:Box::new(Value {ty,value:Expr::Local(*binding)}),index:index.clone(),check_bounds:*check_bounds};
}

#[path = "batches.rs"]
mod batches;

fn specialize(body: &mut Block, fields: &Fields) {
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
    pub(super) fn pack_loop(&self, scope: &Scope, prefix: &[Stmt], body: &Block, rest: &[Stmt]) -> Result<bool> {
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
        let a=&self.a;
        let mark=a.checkpoint();
        let start=a.copy(HP);
        let count=a.num(0);
        let head=a.label();
        let end=a.label();
        let mut inner=scope.clone();
        inner.jumps=Some((head,end));
        let width=plan.len()?;
        a.mark(head);
        for (i,stmt) in steps.iter().enumerate() {
            if i==at {break;}
            if let Stmt::TupleDecl {bindings,value}=stmt
                && let [status,data]=bindings.as_slice()
                && let Some(&projection)=scope.responses.get(data)
            {
                self.project_call(&mut inner,value,*status,*data,projection)?;
            } else {
                self.statement(&mut inner,stmt)?;
            }
        }
        plan.emit(self,&inner,0)?;
        a.bump(width);
        a.dup(count,32);
        a.push_word(1);
        a.op(ADD);
        a.store(count);
        self.block(&inner,&steps.split_off(at))?;
        a.jump(head);
        a.mark(end);
        let data_size=a.bin(HP,SUB,start);
        let ptr=a.copy(HP);
        let header=if selector.is_some() {68} else {64};
        let offsets=elem.dynamic().then(||a.scale(count,true));
        let payload=offsets.map_or(data_size,|n|a.bin(data_size,ADD,n));
        a.dup(payload,32);
        a.push_word(header);
        a.op(ADD);
        if let Some(sig)=selector {a.push(&sig);}
        a.push_word(32);
        a.dup(count,32);
        a.bump(32+header);
        if let Some(offset)=offsets {
            let stop=a.bin(offset,ADD,data_size);
            let next=a.label();
            let done=a.label();
            a.mark(next);
            a.dup(offset,32);
            a.dup(stop,32);
            a.op(EQ);
            a.branch_top(done);
            a.append(offset,32);
            a.dup(offset,32);
            a.push_word(width);
            a.op(ADD);
            a.store(offset);
            a.jump(next);
            a.mark(done);
        }
        a.append_mem(start,data_size);
        a.release(mark,&[ptr]);
        let mut packed=scope.clone();
        packed.vars.insert(id,ptr);
        self.block(&packed,&tail)?;
        Ok(true)
    }
}
