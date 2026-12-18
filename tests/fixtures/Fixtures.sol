// SPDX-License-Identifier: MIT
pragma solidity 0.8.36;

import { ERC20 } from "oz/token/ERC20/ERC20.sol";
import { ERC20Permit } from "oz/token/ERC20/extensions/ERC20Permit.sol";
import { IERC20 } from "oz/token/ERC20/IERC20.sol";

/**
 * @title Asset
 * @dev Local token with standard transfer and permit behavior.
 */
contract Asset is ERC20Permit {
    // ============ Constructor ============

    /** @dev Initializes the signing domain. */
    constructor() ERC20("Mul Asset", "MUL") ERC20Permit("Mul Asset") {}

    // ============ External Write Functions ============

    /**
     * @dev Funds test accounts.
     * @param account Token holder.
     * @param amount Raw units.
     */
    function mint(address account, uint256 amount) external {
        _mint(account, amount);
    }
}

/**
 * @title Router
 * @dev Test venue with V2 and original V3 SwapRouter entry points.
 */
contract Router {
    // ============ Types ============

    /** @dev Original V3 exact-input single-hop tuple. */
    struct ExactInputSingleParams {
        address tokenIn;
        address tokenOut;
        uint24 fee;
        address recipient;
        uint256 deadline;
        uint256 amountIn;
        uint256 amountOutMinimum;
        uint160 sqrtPriceLimitX96;
    }

    // ============ Storage ============

    ///@dev Digest of the last successful swap calldata.
    bytes32 public lastData;

    ///@dev Account charged for the last swap.
    address public payer;

    // ============ External Write Functions ============

    /**
     * @dev Settles a two-token constant-product trade.
     * @param amountIn Input quantity.
     * @param amountOutMin Minimum output.
     * @param path Pair in trade order.
     * @param to Beneficiary.
     * @param deadline Last acceptable timestamp.
     * @return amounts Actual input and output.
     */
    function swapExactTokensForTokens(
        uint256 amountIn, uint256 amountOutMin, address[] calldata path, address to, uint256 deadline
    ) external returns (uint256[] memory amounts) {
        require(block.timestamp <= deadline, "expired");
        amounts = getAmountsOut(amountIn, path);
        require(amounts[1] >= amountOutMin, "minimum");
        _settle(path[0], path[1], to, amountIn, amounts[1]);
    }

    /**
     * @dev Settles at a deterministic unit price less the requested fee.
     * @param p Swap instructions.
     * @return amountOut Net output.
     */
    function exactInputSingle(ExactInputSingleParams calldata p) external payable returns (uint256 amountOut) {
        require(block.timestamp <= p.deadline, "expired");
        require(p.fee == 500 || p.fee == 3000 || p.fee == 10000, "tier");
        require(p.sqrtPriceLimitX96 == 0, "limit");
        amountOut = p.amountIn * (1_000_000 - p.fee) / 1_000_000;
        require(amountOut >= p.amountOutMinimum, "minimum");
        _settle(p.tokenIn, p.tokenOut, p.recipient, p.amountIn, amountOut);
    }

    // ============ Public View Functions ============

    /**
     * @dev Computes a V2 quote from live token reserves.
     * @param amountIn Input quantity.
     * @param path Pair in trade order.
     * @return amounts Quoted input and output.
     */
    function getAmountsOut(uint256 amountIn, address[] calldata path) public view returns (uint256[] memory amounts) {
        require(path.length == 2 && path[0] != path[1], "path");
        uint256 x = IERC20(path[0]).balanceOf(address(this));
        uint256 y = IERC20(path[1]).balanceOf(address(this));
        amounts = new uint256[](2);
        amounts[0] = amountIn;
        amounts[1] = amountIn * 997 * y / (x * 1000 + amountIn * 997);
    }

    // ============ Private Write Functions ============

    /**
     * @dev Moves real token balances and records the call.
     * @param input Sold token.
     * @param output Bought token.
     * @param recipient Beneficiary.
     * @param sold Quantity paid.
     * @param bought Quantity received.
     */
    function _settle(address input, address output, address recipient, uint256 sold, uint256 bought) private {
        require(bought != 0, "zero");
        require(IERC20(input).transferFrom(msg.sender, address(this), sold));
        require(IERC20(output).transfer(recipient, bought));
        lastData = keccak256(msg.data);
        payer = msg.sender;
    }
}

/**
 * @title Book
 * @dev Records complete batches and rejects invalid orders during processing.
 */
contract Book {
    // ============ Types ============

    /** @dev Order with a variable-size memo. */
    struct Order {
        address maker;
        uint256 amount;
        bytes memo;
    }

    // ============ Storage ============

    ///@dev Number of accepted orders.
    uint256 public count;

    ///@dev Cumulative quantity.
    uint256 public total;

    ///@dev Canonical hash of the latest batch.
    bytes32 public digest;

    ///@dev Immediate caller.
    address public sender;

    // ============ External Write Functions ============

    /**
     * @dev Accepts orders in submission order.
     * @param orders Runtime-built order list.
     * @return Current batch digest.
     */
    function submitBatch(Order[] calldata orders) external returns (bytes32) {
        sender = msg.sender;
        for (uint256 i; i < orders.length; ++i) {
            require(orders[i].amount != 0, "empty order");
            total += orders[i].amount;
            ++count;
        }
        digest = keccak256(abi.encode(orders));
        return digest;
    }
}
