

export function formatNumber(value: string) {
  const formatter = new Intl.NumberFormat("en-US", { maximumFractionDigits: 20, useGrouping: true });
  return formatter.format(Number(value));
}
