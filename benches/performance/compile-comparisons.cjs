const fs = require('node:fs');
const path = require('node:path');
const { sources, load } = require('../../tests/common/solidity.cjs');

load('Fixtures.sol');
for (const name of ['LayoutBench', 'CompositeBench', 'ConsumerBench', 'ComparisonRunner']) {
    const content = fs.readFileSync(path.join(__dirname, name + '.sol'), 'utf8');
    sources[name === 'ComparisonRunner' ? 'Runner.sol' : name + '.sol'] = { content };
}
require('./compile.cjs');
