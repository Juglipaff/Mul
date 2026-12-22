use super::*;

#[path = "reply_reference.rs"]
mod reply_reference;

pub(super) const SERVICE: [u8; 20] = [0x88; 20];
pub(super) const AUDITOR: [u8; 20] = [0x77; 20];
const REQUEST: &[u8] = &[0xde, 0xad, 0xbe, 0xef];

fn literal(data: &[u8]) -> String {
    format!("0x{}", hex::encode(data))
}

fn identity() -> [u8; 20] {
    let mut address = [0; 20];
    address[19] = 4;
    address
}

fn send(t: &mut Tape, address: [u8; 20], amount: u128, request: &[u8]) {
    t.push(request);
    t.push(&address);
    t.number(amount);
    t.push(&(request.len() as u32).to_be_bytes());
    t.op(5);
}

fn reply_size(t: &mut Tape, end: u32, len: u32) {
    t.push(&[0; 28]);
    t.range(8, end, 4);
    t.number(len.into());
    t.op(40);
    t.check();
    t.range(10, end, 4);
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Shape {
    List,
    Fixed,
    Groups,
    FixedGroups,
    FixedRows,
}

impl Shape {
    pub(super) fn layout(self) -> (&'static str, &'static str) {
        match self {
            Self::List => ("[]", "rows"),
            Self::Fixed => ("[2]", "rows"),
            Self::Groups => ("[][]", "rows[1]"),
            Self::FixedGroups => ("[][2]", "rows[1]"),
            Self::FixedRows => ("[2][]", "rows[0]"),
        }
    }

    fn header(self, n: u32) -> Vec<u32> {
        match self {
            Self::List => vec![32, n],
            Self::Fixed => vec![32],
            Self::Groups => vec![32, 2, 64, 96, 0, n],
            Self::FixedGroups => vec![32, 64, 96, 0, n],
            Self::FixedRows => vec![32, 1, 32],
        }
    }

    pub(super) fn wire(self, rows: &[(u8, Vec<u8>)], bytes_first: bool) -> Vec<u8> {
        let inner = rows.iter().map(|(id, data)| {
            let mut fields = vec![num((*id).into()), Token::Bytes(data.clone())];
            if bytes_first { fields.reverse(); }
            Token::Tuple(fields)
        }).collect();
        let empty = Token::Array(vec![]);
        let value = match self {
            Self::List => Token::Array(inner),
            Self::Fixed => Token::FixedArray(inner),
            Self::Groups => Token::Array(vec![empty, Token::Array(inner)]),
            Self::FixedGroups => Token::FixedArray(vec![empty, Token::Array(inner)]),
            Self::FixedRows => Token::Array(vec![Token::FixedArray(inner)]),
        };
        encode(&[value])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Action {
    Forward,
    Validate,
    Field,
    Memo,
    Both,
    Iterate,
    Encode,
    Edit,
}

impl Action {
    fn key(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Validate => "validate",
            Self::Field => "project",
            Self::Memo => "memo",
            Self::Both => "two_reads",
            Self::Iterate => "iterate",
            Self::Encode => "encode",
            Self::Edit => "edit",
        }
    }
}

pub(super) struct Batch {
    pub(super) shape: Shape,
    pub(super) rows: Vec<(u8, Vec<u8>)>,
    pub(super) bytes_first: bool,
}

impl Batch {
    pub(super) fn new(shape: Shape, widths: &[usize], seed: u8, bytes_first: bool) -> Self {
        if matches!(shape, Shape::Fixed | Shape::FixedRows) { assert_eq!(widths.len(), 2); }
        let rows = widths.iter().enumerate().map(|(i, &len)| {
            let data = (0..len).map(|k| (seed as usize + 19*i + 13*k) as u8).collect();
            ((seed as usize % 128 + i + 1) as u8, data)
        }).collect();
        Self { shape, rows, bytes_first }
    }

    pub(super) fn wire(&self) -> Vec<u8> {
        self.shape.wire(&self.rows, self.bytes_first)
    }

    fn output(&self, action: Action, pick: usize) -> Vec<u8> {
        let (id, memo) = &self.rows[pick];
        match action {
            Action::Forward | Action::Validate | Action::Encode => frame(&self.wire()),
            Action::Field => word((*id).into()),
            Action::Memo => frame(memo),
            Action::Both => word(u128::from(*id) + memo.len() as u128),
            Action::Iterate => word(self.rows.iter().map(|(i,b)| u128::from(*i) + b.len() as u128).sum()),
            Action::Edit => {
                let mut changed = self.rows.clone();
                changed[pick].0 += 1;
                frame(&self.shape.wire(&changed, self.bytes_first))
            }
        }
    }

    fn program(&self, action: Action, target: [u8; 20], request: &[u8], alias: bool) -> String {
        let (suffix, base) = self.shape.layout();
        let (fields, ty) = if self.bytes_first {
            ("bytes memo;uint id;", "(bytes,uint8)")
        } else {
            ("uint id;bytes memo;", "(uint8,bytes)")
        };
        let payload = if alias { "bytes saved=raw;" } else { "" };
        let blob = if alias { "saved" } else { "raw" };
        let mut program = format!("struct Item {{{fields}}}
            (bool ok,bytes raw)=call({},0,{});
            if(!ok){{revert 'upstream';}}{payload}", literal(&target), literal(request));
        if action != Action::Forward {
            program += &format!("Item{suffix} rows=({ty}{suffix}).decode({blob});");
        }
        let index = if alias {
            program += "uint index=callvalue();";
            "index"
        } else { "callvalue()" };
        let row = format!("{base}[{index}]");
        let encoded = format!("({ty}{suffix}).encode(rows)");
        let exit = match action {
            Action::Forward | Action::Validate => format!("halt {blob};"),
            Action::Field => format!("halt {row}.id;"),
            Action::Memo => format!("halt {row}.memo;"),
            Action::Both => format!("halt {row}.id+len({row}.memo);"),
            Action::Iterate if alias => format!("uint i=len({base});uint sum=0;
                while{{if(i==0){{break;}}i=i-1;sum=sum+len({base}[i].memo)+{base}[i].id;}}halt sum;"),
            Action::Iterate => format!("uint sum=0;uint i=0;
                while{{if(i==len({base})){{break;}}sum=sum+{base}[i].id+len({base}[i].memo);i=i+1;}}halt sum;"),
            Action::Encode => format!("halt {encoded};"),
            Action::Edit => format!("{row}.id={row}.id+1;halt {encoded};"),
        };
        program + &exit
    }

    fn identity_reference(&self, action: Action, request: &[u8]) -> Vec<u8> {
        let mut t = Tape::default();
        let n = self.rows.len() as u32;
        let header = self.shape.header(n);
        let table = 4 + 32 * header.len() as u32;
        let mut cursor = table + 32*n;
        let mut offsets = Vec::new();
        for (_, memo) in &self.rows {
            offsets.push(cursor);
            cursor += 96 + (memo.len() as u32).next_multiple_of(32);
        }
        let len = cursor - 4;
        t.push(&len.to_le_bytes());
        send(&mut t, identity(), 0, request);
        let ok = t.branch();
        let failure = frame(b"upstream");
        t.push(&failure);
        t.range(3, 8 + len, failure.len() as u32);
        t.mark(ok);
        reply_size(&mut t, 4 + len, len);
        if action == Action::Forward { return t.finish(0, cursor); }
        for (i, item) in header.into_iter().enumerate() {
            t.expect(4 + 32*i as u32, item);
        }
        let column = if self.bytes_first { 32 } else { 0 };
        for (i, &pos) in offsets.iter().enumerate() {
            t.expect(table + 32*i as u32, pos-table);
            t.range(8, pos + column, 32);
            t.number(8);
            t.op(50);
            t.number(0);
            t.op(40);
            t.check();
            t.expect(pos + 32 - column, 64);
            t.check_tail(pos + 64, self.rows[i].1.len() as u32);
        }
        if matches!(action, Action::Validate | Action::Encode) { return t.finish(0, cursor); }
        if action == Action::Iterate {
            t.number(0);
            for pos in offsets {
                t.range(8, pos + column, 32);
                t.op(30);
                t.range(8, pos + 64, 32);
                t.op(30);
            }
            return t.finish(cursor, 32);
        }
        let mut branches = Vec::new();
        for pick in 0..n {
            t.op(22);
            t.number(pick.into());
            t.op(40);
            branches.push(t.branch());
        }
        t.range(3, 0, 0);
        for ((branch, pos), (_, memo)) in branches.into_iter().zip(offsets).zip(&self.rows) {
            t.mark(branch);
            match action {
                Action::Field => t.range(2, pos + column, 32),
                Action::Memo => {
                    let width = memo.len() as u32;
                    t.push(&width.to_le_bytes());
                    if width != 0 { t.range(8, pos + 96, width); }
                    t.range(2, cursor, width + 4);
                }
                Action::Both => {
                    t.range(8, pos + column, 32);
                    t.range(8, pos + 64, 32);
                    t.op(30);
                    t.range(2, cursor, 32);
                }
                Action::Edit => {
                    t.range(8, pos + column, 32);
                    t.number(255);
                    t.op(43);
                    t.check();
                    t.range(8, pos + column, 32);
                    t.number(1);
                    t.op(30);
                    t.range(9, pos + column, 32);
                    t.range(2, 0, cursor);
                }
                _ => unreachable!(),
            }
        }
        t.0
    }

    pub(super) fn variant(&self, family: &'static str, name: &str, action: Action, pick: usize, known: bool) -> Variant {
        let target = if known { identity() } else { SERVICE };
        let request = if known { self.wire() } else { REQUEST.to_vec() };
        let variant = Variant::new(family, format!("{name}/{}", action.key()),
            self.program(action, target, &request, true), self.program(action, target, &request, false),
            pick as u128, self.output(action, pick))
            .trace(vec![(target, 0, request.clone())])
            .hand(if known {
                self.identity_reference(action, &request)
            } else {
                reply_reference::program(self.shape, self.bytes_first, action)
            });
        if known { variant } else { variant.reply(target, self.wire(), true) }
    }

    pub(super) fn failed(&self, family: &'static str, name: &str, action: Action, data: Vec<u8>) -> Variant {
        let mut case = self.variant(family, name, action, 0, false);
        case.expected = frame(b"upstream");
        case.contracts.clear();
        case.reply(SERVICE, data, false).reverting()
    }

    pub(super) fn invalid(&self, name: &str, action: Action, kind: usize) -> Variant {
        let mut data = self.wire();
        let start = self.shape.header(self.rows.len() as u32).len()*32;
        let last = self.rows.len()-1;
        let delta = usize::try_from(u32::from_be_bytes(
            data[start+32*last+28..start+32*last+32].try_into().unwrap())).unwrap();
        let row = start+delta;
        let column = if self.bytes_first { 32 } else { 0 };
        match kind {
            0 => data[row+column+30] = 1,
            1 => data[row+32-column+31] = 32,
            2 => data.extend(word(0)),
            3 => { data.pop(); }
            4 => data[start+32*last..start+32*(last+1)].fill(0),
            5 => {
                assert_ne!(self.rows[last].1.len() % 32, 0);
                *data.last_mut().unwrap() = 1;
            }
            6 => data[31] = 64,
            7 => data.clear(),
            _ => unreachable!(),
        }
        let mut case = self.variant("projection", name, action, 0, false);
        case.expected.clear();
        case.revert = true;
        case.contracts.clear();
        case.reply(SERVICE, data, true)
    }
}

pub(super) fn delayed(hops: usize, reply: Vec<u8>, failed: Option<usize>, branch: bool) -> Variant {
    let mut source = String::new();
    let mut control = String::new();
    let mut guards = Vec::new();
    let mut calls = Vec::new();
    let mut tape = Tape::default();
    let mut contracts = Vec::new();
    for i in 0..=hops {
        let target = if i == 0 { SERVICE } else { [AUDITOR[0] + i as u8; 20] };
        let amount = u128::from(i != 0);
        let request = vec![0x42, i as u8];
        let call = format!("(bool ok{i},bytes out{i})=call({},{amount},{});", literal(&target), literal(&request));
        source += &call;
        control += &call;
        if i == 0 {
            source += "bytes saved=out0;";
        }
        guards.push(format!("!ok{i}"));
        calls.push((target, amount, request.clone()));
        send(&mut tape, target, amount, &request);
        if i != 0 {
            let exit = if failed == Some(i) { 0xfd } else { 0xf3 };
            contracts.push((target, vec![0x60,1,0x5f,0x55,0x5f,0x5f,0xa0,0x5f,0x5f,exit]));
        }
    }
    source += &format!("if({}){{revert 'call';}}", guards.join("||"));
    for guard in &guards {
        control += &format!("if({guard}){{revert 'call';}}");
    }
    if branch {
        source += "if(callvalue()>0){bytes copy=saved;halt uint((bool).decode(copy))+len(saved);}halt 0;";
    } else {
        source += "bool flag=(bool).decode(saved);halt len(out0)+uint(flag);";
    }
    control += "halt uint((bool).decode(out0))+len(out0);";
    let valid = reply == word(0) || reply == word(1);
    let expected = if failed.is_some() { frame(b"call") }
        else if valid { word(32 + u128::from(reply[31])) } else { vec![] };
    let name = format!("{hops}/{branch}/{failed:?}/{}",hex::encode(&reply));
    let mut case = Variant::new("deferred", name, source, control, 5, expected)
        .trace(calls).reply(SERVICE, reply.clone(), failed != Some(0));
    case.contracts.extend(contracts);
    let size = reply.len() as u32;
    let end = size + 5 * (hops as u32 + 1);
    let failure = frame(b"call");
    for i in 0..=hops as u32 {
        tape.range(8, size + 5*i + 4, 1);
        let ok = tape.branch();
        tape.push(&failure);
        tape.range(3, end, failure.len() as u32);
        tape.mark(ok);
    }
    tape.push(&[0;28]);
    tape.range(8, size, 4);
    tape.number(32);
    tape.op(40);
    tape.check();
    tape.range(8, 0, 32);
    tape.number(2);
    tape.op(43);
    tape.check();
    tape.range(8, 0, 32);
    tape.number(32);
    tape.op(30);
    case = case.hand(tape.finish(end, 32));
    if failed.is_some() || !valid { case.reverting() } else { case }
}

pub(super) fn dispatch(tags: &[u8], key: u8, shift: u8, mask: u8, nested: bool) -> Variant {
    let value = (u128::from(key) << shift) | ((1u128 << shift)-1);
    let selector = format!("((callvalue() >> {shift}) & {mask})");
    let mut source = "bytes request=0x09;".to_owned();
    let mut control = format!("uint key={selector};bytes input=0x09;");
    let mut options = vec![(0u8, vec![9])];
    let mut selected = vec![9];
    for (i,&tag) in tags.iter().enumerate() {
        let bytes = vec![i as u8+17; [1,31,32,33,65][i%5]];
        let data = literal(&bytes);
        source += &format!("if({selector}=={tag}){{request={data};}}");
        if key & mask == tag { selected = bytes.clone(); }
        options.push((tag, bytes));
    }
    for (tag, data) in options.iter().skip(1).rev() {
        control += &format!("if(key=={tag}){{input={};}}else{{",literal(data));
    }
    control += &"}".repeat(tags.len());
    let callee = if nested { SERVICE } else { identity() };
    let end = |arg: &str| format!("(bool ok,bytes out)=call({},0,{arg});if(!ok){{revert;}}halt out;",
        literal(&callee));
    source += &end("request");
    control += &end("input");
    let mut t = Tape::default();
    let mut patches = Vec::new();
    for (tag, bytes) in options.iter().skip(1).rev() {
        t.op(22);
        if shift > 0 { t.number(shift.into()); t.op(50); }
        t.number(mask.into());
        t.op(46);
        t.number((*tag).into());
        t.op(40);
        patches.push((t.branch(), bytes));
    }
    let emit = |t: &mut Tape, data: &[u8]| {
        let len = data.len() as u32;
        t.push(&len.to_le_bytes());
        send(t, callee, 0, data);
        t.check();
        reply_size(t, 4 + len, len);
        t.range(2,0,4+len);
    };
    emit(&mut t, &options[0].1);
    for (branch, bytes) in patches {
        t.mark(branch);
        emit(&mut t, bytes);
    }
    let mut case = Variant::new("dispatch", format!("{}/{shift}/{mask}/{key}",hex::encode(tags)),
        source, control, value, frame(&selected))
        .trace(vec![(callee,0,selected)]).hand(t.0);
    if nested { case = case.contract(callee, vec![0x36,0x5f,0x5f,0x37,0x36,0x5f,0xf3]); }
    case
}

pub(super) fn cases() -> Vec<Variant> {
    let mut rows = Vec::new();
    for (held, shape, widths, first) in [
        (false, Shape::List, vec![0, 31, 33], false),
        (false, Shape::List, vec![32, 65, 127, 1, 7], false),
        (false, Shape::Fixed, vec![31, 33], true),
        (false, Shape::Groups, vec![0, 64, 97], true),
        (true, Shape::List, vec![1, 65, 0, 32, 33, 7, 129], true),
        (true, Shape::FixedGroups, vec![0, 32, 1], false),
        (true, Shape::FixedRows, vec![63, 65], true),
    ] {
        let batch = Batch::new(shape, &widths, 17, first);
        let group = format!("{shape:?}/{}",widths.len());
        let family = if shape == Shape::List { "opaque" } else { "projection" };
        for known in [false,true] {
            let source = if known { "identity" } else { "contract" };
            let name = format!("{source}/{group}");
            for action in [Action::Forward, Action::Validate, Action::Field, Action::Memo, Action::Both,
                Action::Iterate, Action::Encode, Action::Edit] {
                let mut row = batch.variant(family, &name, action, widths.len()/2, known)
                    .stage(format!("{family}/{name}"),action.key());
                row.held_out = held;
                rows.push(row);
            }
        }
        for (action, data) in [(Action::Field, vec![0xff]), (Action::Encode, batch.wire())] {
            let mut row = batch.failed(family, &format!("failed/{group}"), action, data);
            row.held_out = held;
            rows.push(row);
        }
        for kind in 0..8 {
            for action in [Action::Field,Action::Encode] {
                let mut row = batch.invalid(&format!("invalid/{group}/{kind}"),action,kind);
                row.held_out = held;
                rows.push(row);
            }
        }
    }
    for hops in 1..=3 {
        for data in [word(0), word(1), word(2), vec![], vec![0;31], vec![0;33]] {
            for failed in [None, Some(0), Some(hops)] {
                let mut row = delayed(hops, data.clone(), failed, hops > 1);
                row.held_out = hops == 3;
                rows.push(row);
            }
        }
    }
    for (held, tags, shift, mask) in [
        (false,vec![1,2,3],0,255), (false,vec![9,1,5,1],3,15),
        (true,vec![127,15,0,7,15],11,127), (true,vec![4,3,2,1],1,7),
    ] {
        for key in [0,1,2,3,4,5,7,9,15,127,255] {
            let mut row = dispatch(&tags, key, shift, mask, held);
            row.held_out = held;
            rows.push(row);
        }
    }
    rows
}
