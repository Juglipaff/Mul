// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

import {
    Asset,
    Book,
    Router
} from "./Fixtures.sol";

/**
 * @title Runner
 * @dev Native counterparts with the same external byte results as Multicall4V1.
 */
contract Runner {
    // ============ Storage ============

    ///@dev Input token.
    Asset private immutable _token;
    ///@dev Output token.
    Asset private immutable _out;
    ///@dev Local settlement venue.
    Router private immutable _router;
    ///@dev Batch receiver.
    Book private immutable _book;

    // ============ Constructor ============

    /**
     * @dev Binds the shared benchmark fixtures.
     * @param token Input asset.
     * @param out Output asset.
     * @param router Settlement venue.
     * @param book Batch receiver.
     */
    constructor(Asset token, Asset out, Router router, Book book) {
        _token = token;
        _out = out;
        _router = router;
        _book = book;
    }

    // ============ External Write Functions ============

    /**
     * @dev Returns the input.
     * @return Encoded input.
     */
    function identity() external payable returns (bytes memory) {
        return abi.encode(msg.value);
    }

    /**
     * @dev Applies one affine transform.
     * @return Transformed input.
     */
    function affine() external payable returns (bytes memory) {
        unchecked { return abi.encode(msg.value * 3 + 7); }
    }

    /**
     * @dev Divides with an empty revert on zero.
     * @return Quotient.
     */
    function divide() external payable returns (bytes memory) {
        require(msg.value != 0);
        return abi.encode(1000 / msg.value);
    }

    /**
     * @dev Sums descending integers.
     * @return Sum.
     */
    function sum() external payable returns (bytes memory) {
        uint256 result;
        unchecked {
            for (uint256 i = msg.value; i != 0; --i) result += i;
        }
        return abi.encode(result);
    }

    /**
     * @dev Exercises recursive calls.
     * @return Sum.
     */
    function recursive() external payable returns (bytes memory) {
        return abi.encode(_sum(msg.value));
    }

    /**
     * @dev Computes Fibonacci iteratively.
     * @return Fibonacci number.
     */
    function fibonacci() external payable returns (bytes memory) {
        uint256 a;
        uint256 b = 1;
        unchecked {
            for (uint256 i; i < msg.value; ++i) (a,b) = (b,a+b);
        }
        return abi.encode(a);
    }

    /**
     * @dev Builds the same sequence of words as Mul push.
     * @return Digest of the ABI array.
     */
    function grow() external payable returns (bytes memory) {
        uint256[] memory values = new uint256[](msg.value);
        for (uint256 i; i < msg.value; ++i) values[i] = i;
        return abi.encode(keccak256(abi.encode(values)));
    }

    /**
     * @dev Appends one word per iteration.
     * @return Digest of the concatenated words.
     */
    function appendWords() external payable returns (bytes memory) {
        bytes memory data = hex"";
        for (uint256 i; i < msg.value; ++i) data = bytes.concat(data,bytes32(i));
        return abi.encode(keccak256(data));
    }

    /**
     * @dev Encodes one static and one dynamic slot.
     * @param data Raw byte string.
     * @return Framed ABI tuple.
     */
    function pair(bytes calldata data) external payable returns (bytes memory) {
        return _frame(abi.encode(msg.value, data));
    }

    /**
     * @dev Repeats a balance query.
     * @return Sum of observed balances.
     */
    function reads() external payable returns (bytes memory) {
        uint256 total;
        unchecked {
            for (uint256 i; i < msg.value; ++i) total += _token.balanceOf(address(this));
        }
        return abi.encode(total);
    }

    /**
     * @dev Transfers the specified quantity.
     * @return Success as a uint word.
     */
    function transfer() external payable returns (bytes memory) {
        return abi.encode(_token.transfer(msg.sender, msg.value));
    }

    /**
     * @dev Sends half the current token balance.
     * @return Raw ABI success word.
     */
    function half() external returns (bytes memory) {
        uint256 n = _token.balanceOf(address(this));
        return abi.encode(_token.transfer(msg.sender, n / 2));
    }

    /** @dev Rolls back a completed transfer. */
    function rollback() external payable {
        require(_token.transfer(msg.sender, msg.value));
        revert();
    }

    /**
     * @dev Feeds the quote into a V2 swap.
     * @return Net amount received.
     */
    function v2() external payable returns (bytes memory) {
        address[] memory path = new address[](2);
        path[0] = address(_token);
        path[1] = address(_out);
        require(_token.approve(address(_router),msg.value));
        uint256[] memory quote = _router.getAmountsOut(msg.value,path);
        uint256[] memory paid = _router.swapExactTokensForTokens(msg.value,quote[1],path,msg.sender,4000000000);
        return abi.encode(paid[1]);
    }

    /**
     * @dev Executes a V3 swap using a static tuple.
     * @return Net amount received.
     */
    function v3() external payable returns (bytes memory) {
        require(_token.approve(address(_router),msg.value));
        Router.ExactInputSingleParams memory p = Router.ExactInputSingleParams(
            address(_token),address(_out),3000,msg.sender,4000000000,msg.value,1,0
        );
        return abi.encode(_router.exactInputSingle(p));
    }

    /**
     * @dev Constructs a dynamic batch from one live balance query per order.
     * @return Batch digest.
     */
    function batch() external payable returns (bytes memory) {
        Book.Order[] memory orders = new Book.Order[](msg.value);
        for (uint256 i; i < msg.value; ++i) {
            orders[i] = Book.Order(address(this),_token.balanceOf(address(this)),hex"");
        }
        return abi.encode(_book.submitBatch(orders));
    }

    // ============ External Pure Functions ============

    /**
     * @dev Returns an empty result.
     * @return Empty payload.
     */
    function empty() external pure returns (bytes memory) {
        return hex"";
    }

    /**
     * @dev Computes a digest.
     * @param data Input bytes.
     * @return Framed digest.
     */
    function hashBlob(bytes calldata data) external pure returns (bytes memory) {
        return abi.encodePacked(hex"20000000",keccak256(data));
    }

    /**
     * @dev Copies the middle half of the input.
     * @param data Input bytes.
     * @return Framed slice.
     */
    function middle(bytes calldata data) external pure returns (bytes memory) {
        uint256 start = data.length / 4;
        return _frame(data[start:start+data.length/2]);
    }

    // ============ Private Pure Functions ============

    /**
     * @dev Recursively sums integers.
     * @param n Last integer.
     * @return Sum.
     */
    function _sum(uint256 n) private pure returns (uint256) {
        unchecked { return n == 0 ? 0 : n + _sum(n-1); }
    }

    /**
     * @dev Adds the four-byte little-endian Mul length.
     * @param data Payload.
     * @return Mul bytes value.
     */
    function _frame(bytes memory data) private pure returns (bytes memory) {
        uint256 n = data.length;
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24), data);
    }
}
