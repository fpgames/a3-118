const ENCODER = new TextEncoder();
const CUT = "\n\n（太长了，后面的在会话里看）";

const sizeInJson = (text: string): number => ENCODER.encode(JSON.stringify(text)).length;

export function fit(text: string, limitBytes: number): string {
  if (sizeInJson(text) <= limitBytes) return text;
  let [fits, tooLong] = [0, text.length];
  while (tooLong - fits > 1) {
    const middle = Math.floor((fits + tooLong) / 2);
    if (sizeInJson(text.slice(0, middle) + CUT) <= limitBytes) fits = middle;
    else tooLong = middle;
  }
  return (
    text
      .slice(0, fits)
      .toWellFormed()
      .replace(/\uFFFD$/u, "") + CUT
  );
}
