const { solc: compiler, sources, load } = require('../../tests/common/solidity.cjs');
load('Runner.sol');
const fields = ['abi','evm.bytecode.object'];
const settings = {
    evmVersion: 'cancun', optimizer: {enabled:true, runs:200},
    outputSelection: {
        'Runner.sol':{Runner:fields},
        'Fixtures.sol':{'*':fields},
        'src/Multicall4V1.sol':{Multicall4V1:fields}
    }
};
const compile = compiler.cwrap('solidity_compile','string',['string','number','number']);
const compiled = JSON.parse(compile(JSON.stringify({language:'Solidity', sources, settings}),0,0));
for (const error of compiled.errors ?? []) {
    if (error.severity === 'error') throw new Error(error.formattedMessage);
}
process.stdout.write(JSON.stringify(Object.assign({}, ...Object.values(compiled.contracts))));
