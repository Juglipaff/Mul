use super::*;
use revm::{Database, DatabaseCommit, Evm, EvmContext, InMemoryDB, Inspector, inspector_handle_register};
use revm::interpreter::{CallInputs, CallOutcome, Interpreter};
use revm::primitives::{
    AccountInfo, ExecutionResult, HaltReason, Log, OutOfGasError, Output, ResultAndState, SpecId, TxKind, U256,
};

pub const LIMIT: u64 = 100_000_000;

fn user() -> Address {
    Address::from([0x22;20])
}

#[derive(Default)]
struct Trace {
    steps: u64,
    peak: usize,
    copies: BTreeMap<usize, (u64, u64)>,
    calls: Vec<(Address,Address,U256,Vec<u8>)>,
}

impl<DB: Database> Inspector<DB> for Trace {
    fn step(&mut self, interp: &mut Interpreter, _: &mut EvmContext<DB>) {
        self.steps += 1;
        self.peak = self.peak.max(interp.shared_memory.len());
        if interp.current_opcode() == 0x5e && interp.contract.caller == user() {
            let bytes = interp.stack.peek(2).expect("MCOPY length").to::<u64>();
            let entry = self.copies.entry(interp.program_counter()).or_default();
            entry.0 += bytes;
            entry.1 += 1;
        }
    }

    fn call(&mut self, _: &mut EvmContext<DB>, input: &mut CallInputs) -> Option<CallOutcome> {
        if input.caller != user() {
            self.calls.push((input.caller,input.target_address,input.transfer_value().unwrap_or_default(),input.input.to_vec()));
        }
        None
    }
}

fn transact(db: &mut InMemoryDB, to: TxKind, data: &[u8], value: u128, trace: &mut Trace) -> ResultAndState {
    transact_on(db, to, data, value, trace, SpecId::CANCUN, LIMIT)
}

fn transact_on(
    db: &mut InMemoryDB, to: TxKind, data: &[u8], value: u128, trace: &mut Trace, spec: SpecId,
    gas_limit: u64,
) -> ResultAndState {
    Evm::builder()
        .with_db(db)
        .with_external_context(trace)
        .with_spec_id(spec)
        .modify_cfg_env(|cfg| cfg.chain_id = 31337)
        .modify_block_env(|block| {
            block.timestamp = U256::from(1_700_000_000u64);
            block.gas_limit = U256::from(LIMIT);
            block.basefee = U256::ZERO;
        })
        .modify_tx_env(|tx| {
            tx.caller = user();
            tx.transact_to = to;
            tx.value = U256::from(value);
            tx.data = data.to_vec().into();
            tx.gas_limit = gas_limit;
            tx.gas_price = U256::ZERO;
        })
        .append_handler_register(inspector_handle_register)
        .build().transact().expect("valid benchmark transaction")
}

fn setup(db: &mut InMemoryDB, to: TxKind, data: &[u8]) -> ExecutionResult {
    let run = transact(db,to,data,0,&mut Trace::default());
    assert!(run.result.is_success(),"fixture failure: {:?}",run.result);
    db.commit(run.state);
    run.result
}

#[path = "../../tests/common/solidity.rs"]
pub(super) mod solidity;

fn deploy(db: &mut InMemoryDB, artifacts: &Value, name: &str, args: &[Token]) -> (Address,Value) {
    let mut init = hex::decode(solidity::bytecode(artifacts, name)).expect("validated bytecode");
    init.extend(encode(args));
    let result = setup(db,TxKind::Create,&init);
    let gas = result.gas_used();
    let ExecutionResult::Success {output:Output::Create(runtime,Some(address)),..} = result else {
        panic!("no {name} deployment");
    };
    assert!(!runtime.is_empty());
    (address,json!({"contract":name,"gas":gas,"init_bytes":init.len(),"runtime_bytes":runtime.len(),
        "runtime_keccak":hex::encode(Keccak256::digest(&runtime))}))
}

fn duplicate_site(vm: &InMemoryDB, executor: Address) -> usize {
    let mut probe = vec![0,0,0,0,37];
    probe.extend([0x5e;37]);
    probe.extend([0,0,0,0,8,0,0,0,0,0,0,0,37,8]);
    probe.extend([0,0,0,0,8,0,0,0,0,0,0,0,0,2]);
    let input = abi("multicall(bytes)", &[Token::Bytes(probe)]);
    let mut trace = Trace::default();
    let run = transact(&mut vm.clone(), TxKind::Call(executor), &input, 0, &mut trace);
    assert!(run.result.is_success(), "V1 copy calibration failed");
    let mut sites = trace.copies.into_iter().filter(|(_, stats)| *stats == (37, 1));
    let (site, _) = sites.next().expect("missing V1 DUP copy site");
    assert!(sites.next().is_none(), "ambiguous V1 DUP copy site");
    site
}

pub struct Env {
    duplicate_site: usize,
    pub asset: Address,
    pub out: Address,
    pub router: Address,
    pub book: Address,
    pub executor: Address,
    vm: InMemoryDB,
    native: InMemoryDB,
}

impl Env {
    pub fn fixture() -> (Self, BTreeMap<String, String>, Value) {
        let artifacts = solidity::compile("benches/performance/compile.cjs", &["Runner"]);
        let imports = ["Asset", "Router", "Book"].into_iter()
            .map(|name| (format!("{name}.json"), artifacts[name]["abi"].to_string())).collect();
        let (env, deployment) = Self::from_artifacts(&artifacts);
        (env, imports, deployment)
    }

    pub fn from_artifacts(artifacts: &Value) -> (Self, Value) {
        let mut db = InMemoryDB::default();
        db.insert_account_info(user(),AccountInfo {balance:U256::from(u128::MAX),..Default::default()});
        let (asset,_) = deploy(&mut db,artifacts,"Asset",&[]);
        let (out,_) = deploy(&mut db,artifacts,"Asset",&[]);
        let (router,_) = deploy(&mut db,artifacts,"Router",&[]);
        let (book,_) = deploy(&mut db,artifacts,"Book",&[]);
        let mut vm = db.clone();
        let mut native = db;
        let (executor,v1) = deploy(&mut vm,artifacts,"Multicall4V1",&[]);
        let args = [asset,out,router,book].map(address);
        let (runner,sol) = deploy(&mut native,artifacts,"Runner",&args);
        assert_eq!(runner,executor);
        for db in [&mut vm,&mut native] {
            for (token,recipient,amount) in [(asset,executor,FUNDS),(asset,router,RESERVE_IN),(out,router,RESERVE_OUT)] {
                let mint = abi("mint(address,uint256)",&[address(recipient),num(amount)]);
                setup(db,TxKind::Call(token),&mint);
            }
        }
        let duplicate_site = duplicate_site(&vm, executor);
        let env = Self { asset, out, router, book, executor, duplicate_site, vm, native };
        (env, json!({"multicall4": v1, "solidity": sol}))
    }

    pub fn measure(&self, case: &Case, label: &str, program: Option<&[u8]>) -> (Value,Effects) {
        self.measure_on(case, label, program, SpecId::CANCUN, &[])
    }

    pub const BEHAVIOR_LIMIT: u64 = 20_000_000;

    pub fn measure_on(
        &self, case: &Case, label: &str, program: Option<&[u8]>, spec: SpecId,
        contracts: &[([u8; 20], Vec<u8>)],
    ) -> (Value, Effects) {
        let limit = if spec == SpecId::PRAGUE { Self::BEHAVIOR_LIMIT } else { LIMIT };
        self.measure_limited(case, label, program, spec, contracts, limit)
            .unwrap_or_else(|reason| panic!("{} / {label}: out of gas ({reason:?}), limit {limit}", case.name))
    }

    pub fn measure_limited(
        &self, case: &Case, label: &str, program: Option<&[u8]>, spec: SpecId,
        contracts: &[([u8; 20], Vec<u8>)], gas_limit: u64,
    ) -> Result<(Value, Effects), OutOfGasError> {
        let (mut db,input) = match program {
            Some(code) => (self.vm.clone(),abi("multicall(bytes)",&[Token::Bytes(code.to_vec())])),
            None => (self.native.clone(),case.native.clone()),
        };
        for (address, runtime) in contracts {
            let code = revm::primitives::Bytecode::new_raw(runtime.clone().into());
            let info = AccountInfo::new(U256::ZERO, 1, code.hash_slow(), code);
            db.insert_account_info(Address::from(*address), info);
        }
        let mut trace = Trace::default();
        let run = transact_on(&mut db, TxKind::Call(self.executor), &input, case.value, &mut trace, spec, gas_limit);
        let tag = format!("{} / {label}",case.name);
        let gas = run.result.gas_used();
        let refund = match &run.result {
            ExecutionResult::Success {output:Output::Call(actual),gas_refunded,..} if !case.revert => {
                let expected = encode(&[Token::Bytes(case.expected.clone())]);
                assert_eq!(actual.as_ref(),expected.as_slice(),"{tag}: wrong result");
                *gas_refunded
            }
            ExecutionResult::Revert {output,..} if case.revert => {
                assert_eq!(output.as_ref(),case.expected.as_slice(),"{tag}: wrong revert");
                0
            }
            ExecutionResult::Halt { reason: HaltReason::OutOfGas(reason), .. }
                if matches!(reason, OutOfGasError::Basic | OutOfGasError::Memory) => return Err(*reason),
            other => panic!("{tag}: unexpected result {other:?}"),
        };
        let count = trace.calls.iter().filter(|call| call.0==self.executor).count();
        assert_eq!(count,case.calls,"{tag}: downstream call count");
        let mut storage = BTreeMap::new();
        let mut balances = BTreeMap::new();
        for (account,state) in &run.state {
            for (key,slot) in state.changed_storage_slots() {
                storage.insert((*account,*key),slot.present_value());
            }
            if !state.info.balance.is_zero() {
                balances.insert(*account,state.info.balance);
            }
        }
        if case.revert {
            assert!(storage.is_empty() && run.result.logs().is_empty(),"{tag}: rollback");
        }
        let zero = input.iter().filter(|b| **b==0).count();
        let calldata_gas = (4*zero + 16*(input.len()-zero)) as u64;
        let mut metrics = json!({
            "root_mcopy_bytes":trace.copies.values().map(|v| v.0).sum::<u64>(),
            "tx_gas":gas,"execution_gas":gas+refund-21000-calldata_gas,"refund":refund,
            "calldata_bytes":input.len(),"calldata_gas":calldata_gas,"zero_bytes":zero,
            "steps":trace.steps,"peak_frame_bytes":trace.peak,
            "direct_calls":count,"all_calls":trace.calls.len(),"storage_changes":storage.len(),
            "logs":run.result.logs().len(),"program":program.map(program_stats)
        });
        if program.is_some() {
            let (bytes, count) = trace.copies.get(&self.duplicate_site).copied().unwrap_or_default();
            metrics["copied_bytes"] = json!(bytes);
            metrics["dup_count"] = json!(count);
        }
        Ok((metrics, Effects { calls: trace.calls, storage, balances, logs: run.result.logs().to_vec() }))
    }
}

#[derive(Debug,PartialEq)]
pub struct Effects {
    pub(crate) calls: Vec<(Address,Address,U256,Vec<u8>)>,
    pub(crate) storage: BTreeMap<(Address,U256),U256>,
    pub(crate) balances: BTreeMap<Address,U256>,
    pub(crate) logs: Vec<Log>,
}

fn program_stats(code: &[u8]) -> Value {
    let mut pc = 0;
    let mut histogram = BTreeMap::<String,usize>::new();
    let mut payload = 0;
    while pc<code.len() {
        let op = code[pc];
        *histogram.entry(format!("0x{op:02x}")).or_default() += 1;
        pc += 1;
        if op==0 {
            let n = u32::from_be_bytes(code[pc..pc+4].try_into().unwrap()) as usize;
            payload += n;
            pc += 4+n;
            assert!(pc<=code.len(),"truncated V1 PUSH");
        }
    }
    json!({"bytes":code.len(),"instructions":histogram.values().sum::<usize>(),
        "push_payload_bytes":payload,"static_opcodes":histogram,
        "keccak":hex::encode(Keccak256::digest(code))})
}
