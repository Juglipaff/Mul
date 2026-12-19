// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

/// @dev Counterparts for identity calls, byte hashing and shared helper calls.
abstract contract ConsumerBench {
    function consumerMetadata(bytes calldata pool) external payable returns (bytes memory) {
        (bool ok, bytes memory data) = address(4).call(pool[:msg.value]);
        (bool good, bytes memory other) = address(4).call(abi.encode(msg.value));
        require(good);
        return abi.encode(data.length + (ok ? 1 : 0) + abi.decode(other, (uint256)));
    }

    function consumerForward(bytes calldata pool, address asset, bool rollback) external payable returns (bytes memory) {
        (bool ok, bytes memory data) = address(4).call(pool[:msg.value]);
        (bool paid, bytes memory reply) = asset.call(
            abi.encodeWithSignature("transfer(address,uint256)", msg.sender, 1)
        );
        require(paid && abi.decode(reply, (bool)));
        require(ok && data.length == msg.value);
        (bool echoed, bytes memory output) = address(4).call(data);
        require(echoed);
        bytes memory result = _consumerFrame(output);
        if (rollback) {
            assembly ("memory-safe") {
                revert(add(result, 32), mload(result))
            }
        }
        return result;
    }

    function consumerBoolean() external payable returns (bytes memory) {
        (bool ok, bytes memory data) = address(4).call(abi.encode(msg.value));
        (bool next,) = address(4).call("next");
        require(ok && next);
        bool flag = abi.decode(data, (bool));
        return abi.encode(data.length + (flag ? 1 : 0));
    }

    function consumerDigest(bytes calldata pool, bool framed) external payable returns (bytes memory) {
        bytes memory digest = abi.encode(keccak256(pool[:msg.value % 1024]));
        return framed ? _consumerFrame(digest) : digest;
    }

    function consumerNested(bytes calldata pool) external payable returns (bytes memory) {
        require(msg.value + 7 <= pool.length);
        bytes calldata prefix = pool[:msg.value + 7];
        return abi.encode(keccak256(prefix[7:]));
    }

    function consumerChunks(bytes calldata pool) external payable returns (bytes memory) {
        uint256 n = msg.value / 1024;
        uint256 split = msg.value % 1024;
        return abi.encode(keccak256(bytes.concat(pool[:split], pool[split:n])));
    }

    function consumerProbe(bytes memory init, bytes calldata pool, uint256 mode) external payable returns (bytes memory) {
        address target;
        assembly ("memory-safe") {
            target := create(0, add(init, 32), mload(init))
        }
        require(target != address(0));
        (bool ok, bytes memory reply) = target.call(pool[:msg.value]);
        if (mode == 0) return abi.encode(msg.value + (ok ? 1 : 0));
        if (mode == 1) return abi.encode(msg.value + reply.length);
        require(reply.length == 32);
        if (mode == 2) return abi.encode(msg.value + uint256(bytes32(reply)));
        return abi.encode(msg.value + (abi.decode(reply, (bool)) ? 1 : 0));
    }

    function consumerReads(bytes calldata pool, uint256 steps, uint256 sites) external payable returns (bytes memory) {
        bytes calldata data = pool[:msg.value];
        uint256 total = msg.value;
        unchecked {
            total += _consumerScore(data, steps);
            if (sites >= 2) total += _consumerScore(data, steps);
            if (sites == 4) {
                total += _consumerScore(data, steps);
                total += _consumerScore(data, steps);
            }
        }
        return abi.encode(total);
    }

    function consumerUpdates(uint256 steps, uint256 sites) external payable returns (bytes memory) {
        uint256 live = msg.value * 3;
        uint256 result = _consumerBump(msg.value, steps);
        if (sites >= 2) result = _consumerBump(result, steps);
        if (sites == 4) {
            result = _consumerBump(result, steps);
            result = _consumerBump(result, steps);
        }
        return abi.encode(result + live);
    }

    function _consumerScore(bytes calldata data, uint256 steps) private pure returns (uint256 total) {
        unchecked {
            for (uint256 i; i < steps; ++i) total += data.length;
        }
    }

    function _consumerBump(uint256 x, uint256 steps) private pure returns (uint256) {
        unchecked {
            for (uint256 i; i < steps; ++i) ++x;
        }
        return x;
    }

    function _consumerFrame(bytes memory data) private pure returns (bytes memory) {
        uint256 n = data.length;
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24), data);
    }
}
