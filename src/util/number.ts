

export function formatNumber(value: string, fractionDigits?: number) {
  const digits = fractionDigits ?? 20;
  const formatter = new Intl.NumberFormat("en-US", {
    minimumFractionDigits: fractionDigits ?? 0,
    maximumFractionDigits: digits,
    useGrouping: true,
  });
  return formatter.format(Number(value));
}
