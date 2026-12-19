// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

/**
 * @dev Native controls for runtime row edits, echo calls and paired accumulators.
 */
abstract contract CompositeBench {
    /**
     * @dev Accumulates the sum and the sum of squares separately.
     */
    function squareTotals() external payable returns (bytes memory) {
        uint256 total;
        uint256 squares;
        unchecked {
            for (uint256 i = msg.value; i != 0; --i) {
                total += i;
                squares += i * i;
            }
            return abi.encode(total * 1_000_000 + squares);
        }
    }

    /**
     * @dev Rotates three input bytes while retaining an independent fourth byte.
     */
    function liveRotation() external payable returns (bytes memory) {
        uint256 end = uint8(msg.value >> 8);
        uint256 a = uint8(msg.value >> 16);
        uint256 b = uint8(msg.value >> 24);
        uint256 c = uint8(msg.value >> 32);
        uint256 keep = uint8(msg.value >> 40);
        for (uint256 i = uint8(msg.value); i < end; ++i) {
            (a, b, c) = (b, c, a);
        }
        return abi.encode(((a * 256 + b) * 256 + c) * 256 + keep);
    }

    /**
     * @dev Serializes the original record and its replacement with an optional second row.
     */
    function editedSnapshot(bytes calldata pool, bool array) external payable returns (bytes memory) {
        bytes memory saved = _compositeRow(1, hex"aa");
        bytes memory current = _compositeRow(1, pool[:msg.value]);
        if (array) {
            bytes memory second = _compositeRow(2, hex"bb");
            saved = bytes.concat(_compositeLength(2), saved, second);
            current = bytes.concat(_compositeLength(2), current, second);
        }
        return _compositeFrame(bytes.concat(saved, current));
    }

    /**
     * @dev Returns selected rows, their midpoint snapshot and the concatenated identity replies.
     */
    function echoedRows(bytes calldata pool) external payable returns (bytes memory) {
        uint256 count = uint8(msg.value);
        uint256 period = uint8(msg.value >> 8);
        uint256 width = msg.value >> 16;
        require(period != 0 && width <= pool.length);
        bytes memory rows = _compositeLength(count / period);
        bytes memory saved = _compositeLength(count / 2 / period);
        bytes memory stream;
        for (uint256 i = period; i <= count; i += period) {
            uint256 length = i * 17 % (width + 1);
            (bool ok, bytes memory reply) = address(4).call(pool[:length]);
            require(ok);
            bytes memory row = _compositeRow(i, reply);
            rows = bytes.concat(rows, row);
            if (i <= count / 2) saved = bytes.concat(saved, row);
            stream = bytes.concat(stream, reply);
        }
        return _compositeFrame(bytes.concat(rows, saved, _compositeFrame(stream)));
    }

    function _compositeLength(uint256 n) private pure returns (bytes memory) {
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24));
    }

    function _compositeFrame(bytes memory data) private pure returns (bytes memory) {
        return bytes.concat(_compositeLength(data.length), data);
    }

    function _compositeRow(uint256 id, bytes memory memo) private pure returns (bytes memory) {
        return _compositeFrame(abi.encodePacked(id, _compositeFrame(memo)));
    }
}
