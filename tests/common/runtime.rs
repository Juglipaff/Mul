use std::sync::OnceLock;

use ethabi::{ParamType, Token};
use revm::{Evm, InMemoryDB};
use revm::primitives::{
    AccountInfo, Address, B256, Bytecode, ExecutionResult, Output, SpecId, TxKind, U256, hex,
};
use serde_json::Value;

pub const VM: [u8; 20] = [0x11; 20];
pub const USER: [u8; 20] = [0x22; 20];
pub const MINER: [u8; 20] = [0x33; 20];
pub const ECHO: [u8; 20] = [0x44; 20];
pub const FAIL: [u8; 20] = [0x55; 20];
pub const COUNTER: [u8; 20] = [0x66; 20];
pub const ECHO_CODE: &str = "365f5f37365ff3";

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Returned(Vec<u8>),
    Reverted(Vec<u8>),
}

fn install(db: &mut InMemoryDB, address: [u8; 20], code: &str, balance: u128) {
    install_bytes(db, address, hex::decode(code).unwrap(), balance);
}

fn install_bytes(db: &mut InMemoryDB, address: [u8; 20], code: Vec<u8>, balance: u128) {
    let code = Bytecode::new_raw(code.into());
    let account = AccountInfo::new(U256::from(balance), 1, code.hash_slow(), code);
    db.insert_account_info(Address::from(address), account);
}

fn snapshot() -> InMemoryDB {
    static DB: OnceLock<InMemoryDB> = OnceLock::new();
    DB.get_or_init(|| {
        let root = std::env::var_os("MUL_MULTICALL4_ROOT").map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../multicall4"));
        let path = root.join("out/Multicall4V1.sol/Multicall4V1.json");
        let file = path.display();
        let data = std::fs::read(&path).unwrap_or_else(|e| panic!("Multicall4 artifact {file}: {e}"));
        let artifact: Value = serde_json::from_slice(&data)
            .unwrap_or_else(|e| panic!("{file}: invalid JSON: {e}"));
        let object = artifact["deployedBytecode"]["object"].as_str()
            .unwrap_or_else(|| panic!("{file}: missing deployedBytecode.object string"));
        let runtime = hex::decode(object)
            .unwrap_or_else(|e| panic!("{file}: invalid deployedBytecode hex: {e}"));
        assert!(!runtime.is_empty(), "{file}: empty deployedBytecode.object");
        let mut db = InMemoryDB::default();
        install_bytes(&mut db, VM, runtime, 0);
        install(&mut db, ECHO, ECHO_CODE, 123);
        install(&mut db, FAIL, "365f5f37365ffd", 0);
        install(&mut db, COUNTER, "5f54600101805f555f5260205ff3", 0);
        db.insert_account_info(Address::from(USER), AccountInfo {
            balance: U256::MAX,
            ..Default::default()
        });
        db.block_hashes.insert(U256::from(999), B256::from([0x77; 32]));
        db
    }).clone()
}

pub fn execute(program: &[u8], value: u128) -> Outcome {
    execute_measured(program, value, 20_000_000).0
}

pub fn execute_measured(program: &[u8], value: u128, gas_limit: u64) -> (Outcome, u64) {
    execute_measured_on(SpecId::PRAGUE, program, value, gas_limit)
}

pub fn execute_measured_on(spec: SpecId, program: &[u8], value: u128, gas_limit: u64) -> (Outcome, u64) {
    let mut data = ethabi::short_signature("multicall", &[ParamType::Bytes]).to_vec();
    data.extend(ethabi::encode(&[Token::Bytes(program.to_vec())]));
    let mut evm = Evm::builder()
        .with_db(snapshot())
        .with_spec_id(spec)
        .modify_cfg_env(|cfg| cfg.chain_id = 31337)
        .modify_block_env(|block| {
            block.number = U256::from(1000);
            block.timestamp = U256::from(1_700_000_000u64);
            block.gas_limit = U256::from(30_000_000);
            block.coinbase = Address::from(MINER);
            block.basefee = U256::from(7);
            block.prevrandao = Some(B256::from([0x88; 32]));
        })
        .modify_tx_env(|tx| {
            tx.caller = Address::from(USER);
            tx.transact_to = TxKind::Call(Address::from(VM));
            tx.value = U256::from(value);
            tx.data = data.into();
            tx.gas_limit = gas_limit;
            tx.gas_price = U256::from(11);
        })
        .build();
    let result = evm.transact().expect("valid EVM fixture transaction").result;
    let gas = result.gas_used();
    let outcome = match result {
        ExecutionResult::Success { output: Output::Call(raw), .. } => {
            let decoded = ethabi::decode(&[ParamType::Bytes], &raw).expect("multicall returns ABI bytes");
            assert_eq!(ethabi::encode(&decoded).as_slice(), raw.as_ref(), "noncanonical outer ABI");
            Outcome::Returned(decoded.into_iter().next().unwrap().into_bytes().unwrap())
        }
        ExecutionResult::Revert { output, .. } => Outcome::Reverted(output.to_vec()),
        other => panic!("unexpected VM exit, including out of gas: {other:?}"),
    };
    (outcome, gas)
}

#[test]
fn handwritten_v1_programs_distinguish_return_revert_and_interpreter_errors() {
    let mut program = vec![0,0,0,0,10,0xab,0xcd,0,0,0,0,0,0,0,2,2];
    assert_eq!(execute(&program, 0), Outcome::Returned(vec![0xab,0xcd]));
    *program.last_mut().unwrap() = 3;
    assert_eq!(execute(&program, 0), Outcome::Reverted(vec![0xab,0xcd]));
    assert!(matches!(execute(&[255], 0), Outcome::Reverted(data) if !data.is_empty()));
}
