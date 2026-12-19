// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

import {LayoutBench} from "./LayoutBench.sol";
import {CompositeBench} from "./CompositeBench.sol";
import {ConsumerBench} from "./ConsumerBench.sol";

contract Runner is LayoutBench, CompositeBench, ConsumerBench {
    struct FrameEntry {
        uint256 id;
        bytes body;
    }

    constructor(address, address, address, address) {}

    function checkedInput(address asset) external payable returns (bytes memory) {
        (bool ok, bytes memory reply) = asset.call(
            abi.encodeWithSignature("transfer(address,uint256)", msg.sender, 1)
        );
        require(ok && abi.decode(reply, (bool)));
        if (msg.value == 1) {
            assembly ("memory-safe") {
                mstore(0, 55)
                revert(0, 32)
            }
        }
        require(msg.value == 32);
        return abi.encode(msg.value * 3 + 7);
    }

    function frameEntries(bytes calldata pool) external payable returns (bytes memory) {
        uint256 width = uint8(msg.value >> 8);
        FrameEntry[] memory entries = new FrameEntry[](uint8(msg.value));
        for (uint256 i; i < entries.length; ++i) {
            uint256 id = (msg.value >> 16) + i;
            entries[i] = FrameEntry(id, pool[id:id + width]);
        }
        bytes memory payload = abi.encode(entries);
        uint32 n = uint32(payload.length);
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24), payload);
    }

    function squaresOfBindings(uint256 count) external payable returns (bytes memory) {
        uint256 total;
        unchecked {
            for (uint256 i; i < count; ++i) {
                uint256 x = msg.value + i;
                total += x * x;
            }
        }
        return abi.encode(total);
    }

    function dividedTerms(uint256 count) external payable returns (bytes memory) {
        require(msg.value != 0);
        uint256 term = 300 / msg.value;
        return abi.encode(term * count);
    }

    function repeatedBranch(uint256 count, bool distinct) external payable returns (bytes memory) {
        uint256 term = distinct && msg.value != 0 ? 8 : 7;
        return abi.encode(msg.value + term * count);
    }
}
