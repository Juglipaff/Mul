// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

/**
 * @dev Reference operations for dynamic records with two independently sized byte fields.
 */
abstract contract LayoutBench {
    struct LayoutRow {
        bytes first;
        uint8 id;
        bytes last;
    }

    function packLayout(bytes calldata pool, uint256 mode) external payable returns (bytes memory) {
        uint256 n = uint8(msg.value);
        uint256 left = uint8(msg.value >> 8);
        uint256 right = uint8(msg.value >> 16);
        uint256 limit = mode == 4 ? 2 * n : n;
        LayoutRow[] memory rows = new LayoutRow[](n);
        for (uint256 i = 1; i <= limit; ++i) {
            if (mode == 4 && i % 2 != 0) continue;
            uint256 k = mode == 4 ? i / 2 : i;
            rows[k - 1] = LayoutRow(pool[k:k + left], uint8(k), pool[7:7 + right + k]);
        }
        if (mode == 5) return _layoutFrame(_encodeLayout(rows));
        bytes memory data = abi.encode(rows);
        if (mode == 6) {
            require(data.length > 0);
            return _layoutFrame(data);
        }
        if (mode == 7) {
            rows[0].id = 250;
            return _layoutFrame(bytes.concat(data, abi.encode(rows)));
        }
        if (mode == 1) {
            bytes memory failure = _layoutFrame(data);
            assembly {
                revert(add(failure, 32), mload(failure))
            }
        }
        if (mode == 2) return abi.encode(keccak256(data));
        if (mode == 3) {
            (bool ok, bytes memory reply) = address(4).call(data);
            require(ok);
            return _layoutFrame(reply);
        }
        return _layoutFrame(data);
    }

    function readLayout(bytes calldata input, uint256 shape, uint256 mode) external payable returns (bytes memory) {
        if (mode == 7) {
            (bool paid,) = msg.sender.call{value: 1}("");
            require(paid);
            mode = 2;
        }
        (bool ok, bytes memory raw) = address(4).call(input);
        require(ok);
        if (shape == 1) {
            LayoutRow[5] memory fixedRows = abi.decode(raw, (LayoutRow[5]));
            bytes memory encoded = abi.encode(fixedRows);
            require(keccak256(raw) == keccak256(encoded));
            if (mode == 1) return _layoutFrame(raw);
            if (mode == 2) return abi.encode(fixedRows[msg.value >> 8].id);
            if (mode == 3) return _layoutFrame(encoded);
            if (mode == 5) return _layoutFrame(fixedRows[msg.value >> 8].first);
            if (mode == 6) return _layoutFrame(fixedRows[msg.value >> 8].last);
            uint256 sum;
            for (uint256 i; i < fixedRows.length; ++i) sum += _layoutSize(fixedRows[i]);
            return abi.encode(sum);
        }
        LayoutRow[] memory rows;
        bytes memory canonical;
        if (shape == 2) {
            LayoutRow[][] memory groups = abi.decode(raw, (LayoutRow[][]));
            canonical = abi.encode(groups);
            rows = groups[1];
        } else {
            rows = abi.decode(raw, (LayoutRow[]));
            canonical = abi.encode(rows);
        }
        require(keccak256(raw) == keccak256(canonical));
        if (mode == 1) return _layoutFrame(raw);
        if (mode == 2) return abi.encode(rows[msg.value >> 8].id);
        if (mode == 3) return _layoutFrame(canonical);
        if (mode == 5) return _layoutFrame(rows[msg.value >> 8].first);
        if (mode == 6) return _layoutFrame(rows[msg.value >> 8].last);
        uint256 total;
        for (uint256 i; i < rows.length; ++i) total += _layoutSize(rows[i]);
        return abi.encode(total);
    }

    function _encodeLayout(LayoutRow[] memory rows) private pure returns (bytes memory) {
        return abi.encode(rows);
    }

    function _layoutSize(LayoutRow memory row) private pure returns (uint256) {
        return row.first.length + row.id + row.last.length;
    }

    function _layoutFrame(bytes memory data) private pure returns (bytes memory) {
        uint256 n = data.length;
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24), data);
    }
}
