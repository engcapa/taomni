import { wordSectionNeedsBlankPage } from "./wordFormatting.js";

export function wordSectionNumbers(model) {
  return model.sections.map((section) => {
    const number = model.child(section, "pgNumType");
    const start = model.attr(number, "start");
    return {
      startType: model.attr(model.child(section, "type"), "val"),
      start: /^\+?\d+$/u.test(start ?? "") && Number.isSafeInteger(Number(start)) ? Number(start) : null,
      format: model.attr(number, "fmt"),
    };
  });
}

// A parity break checks the running page number before applying the next
// section's restart. A restarted odd/even section must itself match its parity.
export function numberWordSheets(sheets, rules) {
  const numbered = [];
  let previous;
  let number = 0;
  for (const sheet of sheets) {
    const firstOfSection = sheet.section !== previous?.section;
    const { startType, start, format } = rules[sheet.section] ?? {};
    if (previous && firstOfSection && wordSectionNeedsBlankPage(startType, number + 1)) {
      numbered.push({ ...previous, blank: true, number: ++number });
    }
    number = firstOfSection && start != null ? start : number + 1;
    if (previous && firstOfSection && wordSectionNeedsBlankPage(startType, number)) number++;
    previous = { ...sheet, number, format, firstOfSection };
    numbered.push(previous);
  }
  return numbered;
}

const romanSymbols = [
  [1000, "M"], [900, "CM"], [500, "D"], [400, "CD"], [100, "C"], [90, "XC"], [50, "L"],
  [40, "XL"], [10, "X"], [9, "IX"], [5, "V"], [4, "IV"], [1, "I"],
];

function roman(number) {
  let result = "";
  for (const [value, symbol] of romanSymbols) {
    const count = Math.floor(number / value);
    result += symbol.repeat(count);
    number %= value;
  }
  return result;
}

export function formatWordPageNumber(number, format) {
  if (format === "decimalZero") return String(number).padStart(2, "0");
  if (number > 0 && number <= 3999) {
    if (format === "lowerRoman") return roman(number).toLowerCase();
    if (format === "upperRoman") return roman(number);
  }
  return String(number);
}

export function wordPageFieldValue(field, sheet, total) {
  return field.name === "NUMPAGES"
    ? formatWordPageNumber(total, field.format)
    : formatWordPageNumber(sheet.number, field.format ?? sheet.format);
}
