const fs = require('node:fs');
const path = require('node:path');
const root = path.resolve(process.env.MUL_MULTICALL4_ROOT ?? path.join(__dirname, '../../../multicall4'));
const solc = require(path.join(root, 'soljson-v0.8.36+commit.8a079791.js'));
const sources = {};

function load(name) {
    if (sources[name]) return;
    const file = name === 'Runner.sol' ? path.resolve(__dirname, '../../benches/performance/Runner.sol')
        : name.startsWith('oz/')
        ? path.join(root, 'lib/openzeppelin-contracts/contracts', name.slice(3))
        : name === 'Fixtures.sol' ? path.join(__dirname, '../fixtures', name) : path.join(root, name);
    const content = fs.readFileSync(file, 'utf8');
    sources[name] = { content };
    for (const [, dep] of content.matchAll(/^\s*import\s+[^;]*?["']([^"']+)["']\s*;/gm)) {
        load(dep.startsWith('.') ? path.posix.join(path.posix.dirname(name), dep) : dep);
    }
}

load('src/Multicall4V1.sol');
module.exports = { solc, sources, load };
