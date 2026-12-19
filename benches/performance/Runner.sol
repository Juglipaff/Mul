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
    // ============ Types ============

    /**
     * @dev Nested input with two dynamic tails.
     * @param orders Runtime order array.
     * @param note Batch memo.
     */
    struct Packet {
        Book.Order[] orders;
        bytes note;
    }

    /**
     * @dev Record with a variable length field.
     * @param id Runtime identifier.
     * @param memo Selected memo.
     */
    struct Row {
        uint256 id;
        bytes memo;
    }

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

    /**
     * @dev Fetches a frame through the identity precompile and checks canonical encoding.
     * @param input ABI frame.
     * @param nested Selects packet layout.
     * @param mode Forward, validate, project, re-encode or mutate.
     * @return Framed result or selected word.
     */
    function decodeRecords(bytes calldata input, bool nested, uint256 mode) external payable returns (bytes memory) {
        (bool ok, bytes memory raw) = address(4).call(input);
        require(ok);
        if (mode == 0) return _frame(raw);
        Book.Order[] memory orders;
        bytes memory note;
        if (nested) {
            Packet memory packet = abi.decode(raw, (Packet));
            orders = packet.orders;
            note = packet.note;
        } else {
            orders = abi.decode(raw, (Book.Order[]));
        }
        bytes memory canonical = nested ? abi.encode(Packet(orders, note)) : abi.encode(orders);
        require(keccak256(raw) == keccak256(canonical));
        if (mode == 1) return _frame(raw);
        if (mode == 2) return abi.encode(orders[msg.value >> 8].amount);
        if (mode == 3) return _frame(canonical);
        if (mode == 5) return abi.encode((msg.value >> 8) + 2);
        for (uint256 i; i < orders.length; ++i) ++orders[i].amount;
        return _frame(nested ? abi.encode(Packet(orders, note)) : abi.encode(orders));
    }

    /**
     * @dev Builds runtime orders or consumes the matched prebuilt request.
     * @param pool Source bytes for memo slices.
     * @param prepared Prebuilt control, empty for runtime construction.
     * @param mode Selects return, revert, hash or submission.
     * @param filtered Keeps only selected orders.
     * @return Framed request, digest or Book reply.
     */
    function records(bytes calldata pool, bytes calldata prepared, uint256 mode, bool filtered)
        external payable returns (bytes memory)
    {
        bytes memory data;
        if (prepared.length == 0 || msg.value >> 48 != 0) {
            Book.Order[] memory orders = _orders(pool, filtered);
            if (msg.value >> 48 == 1) return _frame(prepared);
            data = abi.encodeCall(Book.submitBatch, (orders));
        } else {
            data = prepared;
        }
        if (mode == 0) return _frame(data);
        if (mode == 1) _fail(data);
        if (mode == 2) return abi.encode(keccak256(data));
        (bool ok, bytes memory result) = address(_book).call(data);
        if (!ok) _fail(result);
        return result;
    }

    /**
     * @dev Selects ragged rows by runtime rotation.
     * @param bank Memo table.
     * @param prepared Optional prebuilt encoding.
     * @param hash Returns a digest instead of the frame.
     * @return Encoded rows or digest.
     */
    function rotated(bytes[] calldata bank, bytes calldata prepared, bool hash) external payable returns (bytes memory) {
        bytes memory data;
        if (prepared.length == 0) {
            Row[] memory rows = new Row[](uint8(msg.value));
            for (uint256 i; i < rows.length; ++i) {
                uint256 id = (msg.value >> 8) + i;
                rows[i] = Row(id, bank[id % bank.length]);
            }
            data = abi.encode(rows);
        } else {
            data = prepared;
        }
        return hash ? abi.encode(keccak256(data)) : _frame(data);
    }

    /// @dev Builds selected records, their midpoint snapshot and the memo stream.
    function growth(bytes calldata pool, bool echo) external payable returns (bytes memory) {
        uint256 n = uint8(msg.value);
        uint256 period = uint8(msg.value >> 40);
        uint256 width = uint8(msg.value >> 8);
        uint256 start = uint8(msg.value >> 16);
        Book.Order[] memory rows = new Book.Order[](n / period);
        bytes memory stream;
        for (uint256 i = period; i <= n; i += period) {
            uint256 len = width - uint8(msg.value >> 24) * i % (width + 1);
            bytes memory memo = pool[start:start + len];
            if (echo) {
                (bool ok, bytes memory reply) = address(4).call(memo);
                require(ok);
                memo = reply;
            }
            rows[i / period - 1] = Book.Order(address(this), uint8(msg.value >> 32) + i + memo.length, memo);
            stream = bytes.concat(stream, memo);
        }
        uint256 saved = n / 2 / period;
        if (msg.value >> 48 != 0) return abi.encode(rows.length + saved + stream.length);
        return _frame(bytes.concat(_rows(rows, rows.length), _rows(rows, saved), _frame(stream)));
    }

    /// @dev Keeps previous and current generations live across scratch allocations.
    function scratch(bytes calldata pool, bool hashOnly) external payable returns (bytes memory) {
        Book.Order[] memory live = new Book.Order[](2);
        live[0] = Book.Order(address(this), 0, "");
        live[1] = live[0];
        bytes memory saved = _rows(live, 2);
        Book.Order memory other = live[0];
        bytes memory digest;
        uint256 width = msg.value >> 16;
        for (uint256 i = 1; i <= uint8(msg.value); ++i) {
            digest = abi.encode(keccak256(abi.encodePacked(digest, i, pool[:width])));
            if (hashOnly) continue;
            bytes memory memo = pool[:i * 17 % (width + 1)];
            live[i % 2] = Book.Order(address(this), i, memo);
            if (i == uint8(msg.value >> 8)) saved = _rows(live, 2);
            if (i % 3 != 0) other = Book.Order(address(this), i, bytes.concat(memo, hex"ff"));
        }
        return _frame(bytes.concat(_rows(live, 2), saved, _row(other), _frame(digest)));
    }

    /// @dev Validates a reply before reading, editing or removing records.
    function editRecords(bytes calldata input, uint256 mode) external payable returns (bytes memory) {
        (bool ok, bytes memory raw) = address(4).call(input);
        require(ok);
        Book.Order[] memory rows = abi.decode(raw, (Book.Order[]));
        require(keccak256(raw) == keccak256(abi.encode(rows)));
        uint256 n = rows.length;
        if (mode == 0) return abi.encode(msg.value);
        if (mode == 1) return abi.encode(n);
        uint256 sum;
        if (mode == 2) {
            for (uint256 i; i < n; ++i) sum += rows[i].amount + rows[i].memo.length;
            return abi.encode(sum);
        }
        if (mode == 3) return _frame(raw);
        if (mode == 4) {
            ++rows[msg.value].amount;
            return _frame(abi.encode(rows));
        }
        bytes memory saved = _body(rows, n);
        if (mode == 5) {
            for (uint256 i; i < msg.value; ++i) rows[i % n].amount += i;
            return bytes.concat(_little(2 * n), saved, _body(rows, n));
        }
        for (uint256 i; i < msg.value; ++i) sum += rows[--n].amount;
        Book.Order memory last = Book.Order(address(this), sum, abi.encode(msg.value));
        return _frame(bytes.concat(_little(rows.length), saved, _little(n + 1), _body(rows, n), _row(last)));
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

    // ============ Private View Functions ============

    /**
     * @dev Unpacks the benchmark input and constructs selected records.
     * @param pool Memo source.
     * @param filtered Enables conditional insertion.
     * @return orders Runtime records.
     */
    function _orders(bytes calldata pool, bool filtered) private view returns (Book.Order[] memory orders) {
        uint256 count = uint8(msg.value);
        uint256 width = uint8(msg.value >> 8);
        uint256 start = uint8(msg.value >> 16);
        uint256 trim = uint8(msg.value >> 24);
        uint256 seed = uint8(msg.value >> 32);
        orders = new Book.Order[](filtered ? count - (count + 2) / 3 : count);
        uint256 j;
        for (uint256 i = 1; i <= count; ++i) {
            if (filtered && i % 3 == 1) continue;
            uint256 amount = i == msg.value >> 40 ? 0 : seed + i;
            uint256 size = width - trim * i % (width + 1);
            orders[j++] = Book.Order(address(this), amount, pool[start:start + size]);
        }
    }

    // ============ Private Pure Functions ============

    function _little(uint256 n) private pure returns (bytes memory) {
        return abi.encodePacked(uint8(n), uint8(n >> 8), uint8(n >> 16), uint8(n >> 24));
    }

    function _row(Book.Order memory row) private pure returns (bytes memory) {
        return _frame(abi.encodePacked(row.maker, row.amount, _frame(row.memo)));
    }

    function _body(Book.Order[] memory rows, uint256 n) private pure returns (bytes memory data) {
        for (uint256 i; i < n; ++i) data = bytes.concat(data, _row(rows[i]));
    }

    function _rows(Book.Order[] memory rows, uint256 n) private pure returns (bytes memory) {
        return bytes.concat(_little(n), _body(rows, n));
    }

    /**
     * @dev Reverts with a Mul byte sequence.
     * @param data Raw payload.
     */
    function _fail(bytes memory data) private pure {
        bytes memory framed = _frame(data);
        assembly { revert(add(framed, 32), mload(framed)) }
    }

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
