use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;
use revm::primitives::hex;

pub fn hexdata(b: &[u8]) -> String {
    format!("0x{}",hex::encode(b))
}

pub fn raw(s: &str) -> Vec<u8> {
    hex::decode(s.strip_prefix("0x").expect("RPC hex data")).unwrap()
}

pub fn addr(s: &str) -> Token {
    Token::Address(ethabi::Address::from_slice(&raw(s)))
}

pub fn num(n: u128) -> Token {
    Token::Uint(n.into())
}

pub fn word(n: u128) -> Vec<u8> {
    encode(&[num(n)])
}

pub fn bytes(payload: &[u8]) -> Vec<u8> {
    [(payload.len() as u32).to_le_bytes().to_vec(),payload.to_vec()].concat()
}

pub fn calldata(sig: &str, args: &[Token]) -> Vec<u8> {
    [Keccak256::digest(sig.as_bytes())[..4].to_vec(),encode(args)].concat()
}

fn contracts() -> &'static Value {
    static ARTIFACTS: OnceLock<Value> = OnceLock::new();
    ARTIFACTS.get_or_init(|| {
        let out = Command::new("node").arg(concat!(env!("CARGO_MANIFEST_DIR"),"/tests/m12/compile.cjs"))
            .output().expect("Node.js required for local solc-js fixtures");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    })
}

struct Node {
    child: Child,
    port: u16,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Node {
    fn start() -> Self {
        let port = TcpListener::bind(("127.0.0.1",0)).unwrap().local_addr().unwrap().port();
        let child = Command::new("anvil")
            .args(["--host","127.0.0.1","--port",&port.to_string(),"--chain-id","31337",
                "--hardfork","cancun","--gas-limit","100000000","--silent"])
            .stdout(Stdio::null()).spawn().expect("Anvil required for M12");
        let mut node = Self { child, port };
        for _ in 0..300 {
            assert!(node.child.try_wait().unwrap().is_none(), "Anvil exited before startup");
            if TcpStream::connect(("127.0.0.1",port)).is_ok() {
                assert_eq!(node.rpc("eth_chainId",json!([])), "0x7a69");
                return node;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("Anvil failed to start");
    }

    fn request(&self, method: &str, params: Value) -> Value {
        let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
        let mut socket = TcpStream::connect(("127.0.0.1",self.port)).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        write!(socket,"POST / HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", self.port,body.len(),body).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        let (header,body) = response.split_once("\r\n\r\n").expect("Anvil HTTP response");
        assert!(header.starts_with("HTTP/1.1 200"),"{header}");
        serde_json::from_str(body).unwrap_or_else(|e| panic!("{method}: {e}: {body}"))
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let result = self.request(method,params);
        result.get("result").unwrap_or_else(|| panic!("{method}: {result}")).clone()
    }

    fn send(&self, tx: Value, success: bool) -> Value {
        let hash = self.rpc("eth_sendTransaction",json!([tx]));
        for _ in 0..100 {
            let receipt = self.rpc("eth_getTransactionReceipt",json!([hash]));
            if !receipt.is_null() {
                assert_eq!(receipt["status"],if success {"0x1"} else {"0x0"},"{receipt}");
                if !success {
                    assert_eq!(receipt["logs"],json!([]));
                }
                return receipt;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("no receipt for {hash}");
    }
}

pub struct Chain {
    node: Node,
    snapshot: Value,
    pub user: String,
    pub recipient: String,
    pub vm: String,
    pub token: String,
    pub output: String,
    pub router: String,
    pub book: String,
}

thread_local! {
    static LOCAL: std::cell::RefCell<Chain> = std::cell::RefCell::new(Chain::new());
}

pub fn scenario(f: impl FnOnce(&Chain)) {
    LOCAL.with(|cell| {
        let mut c = cell.borrow_mut();
        assert_eq!(c.node.rpc("evm_revert",json!([c.snapshot])),true);
        c.snapshot = c.node.rpc("evm_snapshot",json!([]));
        f(&c);
    });
}

impl Chain {
    fn new() -> Self {
        let artifacts = contracts();
        let node = Node::start();
        let accounts = node.rpc("eth_accounts",json!([]));
        let user = accounts[0].as_str().unwrap().to_owned();
        let recipient = accounts[1].as_str().unwrap().to_owned();
        let deploy = |name: &str| {
            let code = artifacts[name]["evm"]["bytecode"]["object"].as_str().unwrap();
            assert!(!code.is_empty());
            let receipt = node.send(json!({"from":user,"data":format!("0x{code}"),"gas":"0x3938700"}),true);
            let address = receipt["contractAddress"].as_str().unwrap().to_owned();
            assert_ne!(node.rpc("eth_getCode",json!([address,"latest"])),"0x");
            address
        };
        let vm = deploy("Multicall4V1");
        let token = deploy("Asset");
        let output = deploy("Asset");
        let router = deploy("Router");
        let book = deploy("Book");
        let snapshot = node.rpc("evm_snapshot",json!([]));
        Self {node,snapshot,user,recipient,vm,token,output,router,book}
    }

    pub fn sign(&self, typed: Value) -> Vec<u8> {
        let result = self.node.rpc("eth_signTypedData_v4",json!([self.user,typed]));
        raw(result.as_str().unwrap())
    }

    pub fn read(&self, target: &str, sig: &str, args: &[Token]) -> Vec<u8> {
        let data = hexdata(&calldata(sig,args));
        let result = self.node.rpc("eth_call",json!([{"from":self.user,"to":target,"data":data},"latest"]));
        raw(result.as_str().unwrap())
    }

    pub fn mint(&self, token: &str, owner: &str, amount: u128) {
        let data = hexdata(&calldata("mint(address,uint256)",&[addr(owner),num(amount)]));
        self.node.send(json!({"from":self.user,"to":token,"data":data,"gas":"0x100000"}),true);
    }

    pub fn balance(&self, token: &str, owner: &str, expected: u128) {
        assert_eq!(self.read(token,"balanceOf(address)",&[addr(owner)]),word(expected),"{token} holder {owner}");
    }

    pub fn allowance(&self, owner: &str, spender: &str, expected: u128) {
        assert_eq!(self.read(&self.token,"allowance(address,address)",&[addr(owner),addr(spender)]),word(expected));
    }

    pub fn compile(&self, source: &str) -> Vec<u8> {
        let dir = common::Workspace::new();
        let source = source.replace("$TOKEN",&self.token).replace("$OUT",&self.output)
            .replace("$TO",&self.recipient).replace("$ROUTER",&self.router).replace("$BOOK",&self.book);
        std::fs::write(dir.0.join("main.mul"),&source).unwrap();
        for name in ["Asset","Router","Book"] {
            std::fs::write(dir.0.join(format!("{name}.json")),contracts()[name]["abi"].to_string()).unwrap();
        }
        std::fs::create_dir(dir.0.join("lib")).unwrap();
        for (name,body) in [("safe.mul",include_str!("safe.mul")),("payments.mul",include_str!("payments.mul"))] {
            std::fs::write(dir.0.join("lib").join(name),body).unwrap();
        }
        let out = dir.run(&["main.mul","program.bin"]);
        assert!(out.status.success(),"{source}\n{}",String::from_utf8_lossy(&out.stderr));
        let code = std::fs::read(dir.0.join("program.bin")).unwrap();
        assert!(!code.is_empty());
        code
    }

    fn tx(&self, program: &[u8], value: u128) -> Value {
        let data = hexdata(&calldata("multicall(bytes)",&[Token::Bytes(program.to_vec())]));
        json!({"from":self.user,"to":self.vm,"data":data,"value":format!("0x{value:x}"),"gas":"0x3938700"})
    }

    pub fn simulate(&self, program: &[u8], value: u128) -> Result<Vec<u8>,Vec<u8>> {
        let response = self.node.request("eth_call",json!([self.tx(program,value),"latest"]));
        if let Some(error) = response.get("error") {
            let data = error["data"].as_str().unwrap_or_else(|| panic!("unexpected RPC error {error}"));
            assert!(error["message"].as_str().unwrap().contains("revert"),"{error}");
            return Err(raw(data));
        }
        let encoded = raw(response["result"].as_str().unwrap());
        let decoded = ethabi::decode(&[ethabi::ParamType::Bytes],&encoded).unwrap();
        assert_eq!(encode(&decoded),encoded);
        Ok(decoded.into_iter().next().unwrap().into_bytes().unwrap())
    }

    pub fn submit(&self, program: &[u8], expected: Result<&[u8],&[u8]>) -> Value {
        assert_eq!(self.simulate(program,0).as_deref().map_err(Vec::as_slice),expected);
        self.node.send(self.tx(program,0),expected.is_ok())
    }

    pub fn success(&self, source: &str, expected: &[u8]) -> Value {
        self.submit(&self.compile(source),Ok(expected))
    }

    pub fn revert(&self, source: &str, expected: &[u8]) {
        self.submit(&self.compile(source),Err(expected));
    }
}
