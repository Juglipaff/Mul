use revm::{Database, EvmContext, Inspector, inspector_handle_register};
use revm::interpreter::{CallInputs, CallOutcome};
use revm::primitives::Log;
use std::collections::BTreeMap;

pub const REJECT: [u8; 20] = [0x77; 20];

type Call = (Address, Address, U256, Vec<u8>);

#[derive(Default)]
struct Trace(Vec<Call>);

impl<DB: Database> Inspector<DB> for Trace {
    fn call(&mut self, _: &mut EvmContext<DB>, input: &mut CallInputs) -> Option<CallOutcome> {
        if input.caller != Address::from(USER) {
            self.0.push((input.caller, input.target_address,
                input.transfer_value().unwrap_or_default(), input.input.to_vec()));
        }
        None
    }
}

#[derive(Debug, PartialEq)]
pub struct Observation {
    result: Outcome,
    calls: Vec<Call>,
    balances: BTreeMap<Address, U256>,
    writes: BTreeMap<(Address, U256), U256>,
    logs: Vec<Log>,
}

fn initial() -> BTreeMap<Address, U256> {
    let mut balances = BTreeMap::new();
    for address in [VM, USER, ECHO, FAIL, COUNTER, REJECT] {
        balances.insert(Address::from(address), U256::ZERO);
    }
    balances.insert(Address::from(USER), U256::MAX);
    balances.insert(Address::from(ECHO), U256::from(123));
    balances
}

pub fn model(case: &Value) -> Observation {
    let payload = hex::decode(case["payload"].as_str().unwrap()).unwrap();
    let revert = case["revert"].as_bool().unwrap();
    let mut balances = initial();
    let mut writes = BTreeMap::new();
    let mut logs = Vec::new();
    let mut calls = Vec::new();
    let vm = Address::from(VM);
    let value = U256::from(case["value"].as_u64().unwrap());
    if !revert {
        *balances.get_mut(&Address::from(USER)).unwrap() -= value;
        balances.insert(vm, value);
    }
    for call in case["calls"].as_array().unwrap() {
        let to = Address::from_slice(&hex::decode(call[0].as_str().unwrap()).unwrap());
        let amount = U256::from(call[1].as_u64().unwrap());
        let data = hex::decode(call[2].as_str().unwrap()).unwrap();
        calls.push((vm, to, amount, data));
        if revert || to == Address::from(FAIL) || to == Address::from(REJECT) || amount > balances[&vm] {
            continue;
        }
        *balances.get_mut(&vm).unwrap() -= amount;
        *balances.get_mut(&to).unwrap() += amount;
        if to == Address::from(COUNTER) {
            let count = writes.entry((to, U256::ZERO)).or_insert(U256::ZERO);
            *count += U256::from(1);
            logs.push(Log::new(to, vec![], count.to_be_bytes::<32>().to_vec().into()).unwrap());
        }
    }
    let result = if revert { Outcome::Reverted(payload) } else { Outcome::Returned(payload) };
    Observation { result, calls, balances, writes, logs }
}

pub fn observe(program: &[u8], value: u64) -> (Observation, u64) {
    observe_on(SpecId::PRAGUE, program, value)
}

pub fn observe_on(spec: SpecId, program: &[u8], value: u64) -> (Observation, u64) {
    let mut db = snapshot();
    install(&mut db, COUNTER, "5f54600101805f555f5260205fa060205ff3", 0);
    install(&mut db, REJECT, "5f54600101805f555f5260205fa060205ffd", 0);
    let mut data = ethabi::short_signature("multicall", &[ParamType::Bytes]).to_vec();
    data.extend(ethabi::encode(&[Token::Bytes(program.to_vec())]));
    let mut trace = Trace::default();
    let run = Evm::builder()
        .with_db(db)
        .with_external_context(&mut trace)
        .with_spec_id(spec)
        .modify_cfg_env(|cfg| cfg.chain_id = 31337)
        .modify_block_env(|block| {
            block.gas_limit = U256::from(30_000_000);
            block.basefee = U256::ZERO;
        })
        .modify_tx_env(|tx| {
            tx.caller = Address::from(USER);
            tx.transact_to = TxKind::Call(Address::from(VM));
            tx.value = U256::from(value);
            tx.data = data.into();
            tx.gas_limit = 25_000_000;
            tx.gas_price = U256::ZERO;
        })
        .append_handler_register(inspector_handle_register)
        .build().transact().expect("valid differential transaction");
    let gas = run.result.gas_used();
    let logs = run.result.logs().to_vec();
    let result = match run.result {
        ExecutionResult::Success { output: Output::Call(raw), .. } => {
            let decoded = ethabi::decode(&[ParamType::Bytes], &raw).expect("outer bytes");
            assert_eq!(ethabi::encode(&decoded).as_slice(), raw.as_ref());
            Outcome::Returned(decoded.into_iter().next().unwrap().into_bytes().unwrap())
        }
        ExecutionResult::Revert { output, .. } => Outcome::Reverted(output.to_vec()),
        other => panic!("abnormal VM exit: {other:?}"),
    };
    let mut balances = initial();
    let mut writes = BTreeMap::new();
    for (address, account) in run.state {
        if balances.contains_key(&address) || account.info.balance != U256::ZERO {
            balances.insert(address, account.info.balance);
        }
        for (key, slot) in account.changed_storage_slots() {
            writes.insert((address, *key), slot.present_value());
        }
    }
    (Observation { result, calls: trace.0, balances, writes, logs }, gas)
}
