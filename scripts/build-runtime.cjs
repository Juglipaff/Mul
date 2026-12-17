const { solc, sources } = require('../tests/common/solidity.cjs');

const source = 'src/Multicall4V1.sol';
const contract = 'Multicall4V1';
const input = {
    language: 'Solidity',
    sources,
    settings: {
        evmVersion: 'prague',
        optimizer: { enabled: false, runs: 200 },
        outputSelection: { [source]: { [contract]: ['evm.deployedBytecode.object'] } }
    }
};

const compile = solc.cwrap('solidity_compile', 'string', ['string', 'number', 'number']);
const output = JSON.parse(compile(JSON.stringify(input), 0, 0));
for (const error of output.errors ?? []) {
    if (error.severity === 'error') throw new Error(error.formattedMessage);
}

const runtime = output.contracts?.[source]?.[contract]?.evm?.deployedBytecode?.object;
if (!runtime || !/^(?:[0-9a-f]{2})+$/i.test(runtime)) {
    throw new Error('Missing or malformed Multicall4V1 deployed bytecode');
}
process.stdout.write(JSON.stringify({ deployedBytecode: { object: '0x' + runtime } }));
