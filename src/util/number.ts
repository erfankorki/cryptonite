export function formatNumber(value: string, fractionDigits?: number) {
  const trimmed = value.trim();
  if (!trimmed) return value;
  const negative = trimmed.startsWith("-");
  const raw = negative ? trimmed.slice(1) : trimmed;
  const [wholeRaw, fracRaw = ""] = raw.split(".");
  if (!/^\d+$/.test(wholeRaw) || (fracRaw !== "" && !/^\d+$/.test(fracRaw))) {
    return value;
  }
  const whole = wholeRaw.replace(/^0+(?=\d)/, "") || "0";
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  let frac = fracRaw;
  if (fractionDigits !== undefined) {
    frac = frac.padEnd(fractionDigits, "0").slice(0, fractionDigits);
  } else {
    frac = frac.replace(/0+$/, "");
  }
  const body = frac ? `${grouped}.${frac}` : grouped;
  return negative ? `-${body}` : body;
}
