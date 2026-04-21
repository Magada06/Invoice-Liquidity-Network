// Token decimals on Stellar (amounts stored as stroops / base units)
const TOKEN_DECIMALS: Record<string, number> = {
  // XLM Stellar Asset Contract (testnet)
  CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC: 7,
  // USDC SAC (7 decimal places on Stellar)
  USDC: 7,
  // EURC SAC (6 decimal places)
  EURC: 6,
};

const TOKEN_SYMBOLS: Record<string, string> = {
  CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC: "XLM",
  USDC: "USDC",
  EURC: "EURC",
};

/**
 * Format a raw stroop/base-unit amount into a human-readable token string.
 *
 * @param amount   - Raw amount in base units (stroops)
 * @param tokenId  - Token contract address or symbol key
 * @returns        - Formatted string e.g. "100.0000000 XLM"
 */
export function formatTokenAmount(amount: bigint | number, tokenId: string): string {
  const decimals = TOKEN_DECIMALS[tokenId] ?? 7;
  const symbol = TOKEN_SYMBOLS[tokenId] ?? tokenId.slice(0, 4);

  const divisor = BigInt(10 ** decimals);
  const raw = BigInt(amount);

  const whole = raw / divisor;
  const frac = (raw % divisor).toString().padStart(decimals, "0");

  return `${whole}.${frac} ${symbol}`;
}

/**
 * Convert a human-readable token amount to base units (stroops).
 *
 * @param amount   - Human-readable amount e.g. 100.5
 * @param tokenId  - Token contract address or symbol key
 * @returns        - Amount in base units as bigint
 */
export function toBaseUnits(amount: number, tokenId: string): bigint {
  const decimals = TOKEN_DECIMALS[tokenId] ?? 7;
  return BigInt(Math.round(amount * 10 ** decimals));
}
