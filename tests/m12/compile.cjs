const { solc, sources, load } = require('../common/solidity.cjs');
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
