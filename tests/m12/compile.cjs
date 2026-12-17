const fs = require('node:fs');
const path = require('node:path');
const sibling = path.resolve(__dirname, '../../../multicall4');
const solc = require(path.join(sibling, 'soljson-v0.8.36+commit.8a079791.js'));
const sources = {};

function load(name) {
    if (sources[name]) return;
    const file = name.startsWith('oz/')
        ? path.join(sibling, 'lib/openzeppelin-contracts/contracts', name.slice(3))
        : name === 'Fixtures.sol' ? path.join(__dirname, name) : path.join(sibling, name);
    const content = fs.readFileSync(file, 'utf8');
    sources[name] = { content };
    for (const [, dep] of content.matchAll(/^\s*import\s+[^;]*?["']([^"']+)["']\s*;/gm)) {
        load(dep.startsWith('.') ? path.posix.join(path.posix.dirname(name), dep) : dep);
    }
}

load('src/Multicall4V1.sol');
load('Fixtures.sol');
const input = {
    language: 'Solidity',
    sources,
    settings: {
        optimizer: { enabled: true, runs: 200 },
        evmVersion: 'cancun',
        outputSelection: {
            'Fixtures.sol': { '*': ['abi', 'evm.bytecode.object'] },
            'src/Multicall4V1.sol': { Multicall4V1: ['evm.bytecode.object'] }
        }
    }
};
const compile = solc.cwrap('solidity_compile', 'string', ['string', 'number', 'number']);
const output = JSON.parse(compile(JSON.stringify(input), 0, 0));
for (const e of output.errors ?? []) {
    if (e.severity === 'error') throw new Error(e.formattedMessage);
}
process.stdout.write(JSON.stringify({
    ...output.contracts['Fixtures.sol'],
    ...output.contracts['src/Multicall4V1.sol']
}));
