const fs = require('node:fs');
const path = require('node:path');
const sibling = path.resolve(__dirname, '../../../multicall4');
const compiler = require(path.join(sibling, 'soljson-v0.8.36+commit.8a079791.js'));
const sources = {};
function include(name) {
    if (sources[name]) return;
    const file = name === 'Runner.sol' ? path.join(__dirname, name)
        : name === 'Fixtures.sol' ? path.resolve(__dirname, '../../tests/m12/Fixtures.sol')
        : name.startsWith('oz/') ? path.join(sibling, 'lib/openzeppelin-contracts/contracts', name.slice(3))
        : path.join(sibling, name);
    const content = fs.readFileSync(file, 'utf8');
    sources[name] = {content};
    for (const [, dep] of content.matchAll(/^\s*import\s+[^;]*?["']([^"']+)["']\s*;/gm)) {
        include(dep.startsWith('.') ? path.posix.join(path.posix.dirname(name), dep) : dep);
    }
}
include('src/Multicall4V1.sol');
include('Runner.sol');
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
