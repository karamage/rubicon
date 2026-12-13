// Amounts are integer yen (PAY-001).
export function charge(amountYen: number): number {
  if (!Number.isInteger(amountYen)) throw new Error("amount must be integer yen");
  return amountYen;
}
