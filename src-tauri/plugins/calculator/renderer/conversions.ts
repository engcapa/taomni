import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import { PI } from "./numbers";

export type Unit = readonly [
  key: string, symbol: string, en: string, zh: string, multiplier: Decimal.Value, divisor?: Decimal.Value, offset?: Decimal.Value,
];

interface UnitGroup {
  key: string;
  en: string;
  zh: string;
  units: readonly Unit[];
}

function storageUnits(): Unit[] {
  const units: Unit[] = [
    ["bit", "b", "Bits", "比特", 1, 8],
    ["byte", "B", "Bytes", "字节", 1],
    ["nibble", "nibble", "Nibbles", "半字节", 1, 2],
  ];
  const prefixes = [
    ["k", "Ki", "Kilo", "Kibi", "千"], ["M", "Mi", "Mega", "Mebi", "兆"],
    ["G", "Gi", "Giga", "Gibi", "吉"], ["T", "Ti", "Tera", "Tebi", "太"],
    ["P", "Pi", "Peta", "Pebi", "拍"], ["E", "Ei", "Exa", "Exbi", "艾"],
    ["Z", "Zi", "Zetta", "Zebi", "泽"], ["Y", "Yi", "Yotta", "Yobi", "尧"],
  ];
  for (const [index, [decimal, binary, enDecimal, enBinary, zh]] of prefixes.entries()) {
    const decimalFactor = (1000n ** BigInt(index + 1)).toString();
    const binaryFactor = (1024n ** BigInt(index + 1)).toString();
    units.push(
      [decimal + "b", decimal + "b", enDecimal + "bits", zh + "比特", decimalFactor, 8],
      [decimal + "B", decimal + "B", enDecimal + "bytes", zh + "字节", decimalFactor],
      [binary + "b", binary + "b", enBinary + "bits", zh + "二进制比特", binaryFactor, 8],
      [binary + "B", binary + "B", enBinary + "bytes", zh + "二进制字节", binaryFactor],
    );
  }
  return units;
}

export const unitGroups: readonly UnitGroup[] = [
  { key: "angle", en: "Angle", zh: "角度", units: [
    ["degree", "°", "Degrees", "度", PI, 180],
    ["radian", "rad", "Radians", "弧度", 1],
    ["gradian", "grad", "Gradians", "百分度", PI, 200],
  ] },
  { key: "length", en: "Length", zh: "长度", units: [
    ["parsec", "pc", "Parsecs", "秒差距", "30857000000000000"],
    ["lightyear", "ly", "Light years", "光年", "9460730472580800"],
    ["astronomical-unit", "au", "Astronomical units", "天文单位", "149597870700"],
    ["rack-unit", "U", "Rack units", "机架单位", "0.04445"],
    ["nautical-mile", "nmi", "Nautical miles", "海里", 1852],
    ["mile", "mi", "Miles", "英里", "1609.344"],
    ["kilometer", "km", "Kilometers", "千米", 1000],
    ["cable", "cb", "Cables", "链", "219.456"],
    ["fathom", "ftm", "Fathoms", "英寻", "1.8288"],
    ["meter", "m", "Meters", "米", 1],
    ["yard", "yd", "Yards", "码", "0.9144"],
    ["foot", "ft", "Feet", "英尺", "0.3048"],
    ["inch", "in", "Inches", "英寸", "0.0254"],
    ["centimeter", "cm", "Centimeters", "厘米", "0.01"],
    ["millimeter", "mm", "Millimeters", "毫米", "0.001"],
    ["micrometer", "μm", "Micrometers", "微米", "0.000001"],
    ["nanometer", "nm", "Nanometers", "纳米", "0.000000001"],
    ["point", "pt", "Publishing points", "排版点", "0.0254", 72],
  ] },
  { key: "speed", en: "Speed", zh: "速度", units: [
    ["kilometers-hour", "km/h", "Kilometers per hour", "千米每小时", 1, "3.6"],
    ["miles-hour", "mph", "Miles per hour", "英里每小时", "0.44704"],
    ["meters-second", "m/s", "Meters per second", "米每秒", 1],
    ["feet-second", "ft/s", "Feet per second", "英尺每秒", "0.3048"],
    ["knot", "kt", "Knots", "节", 1852, 3600],
  ] },
  { key: "area", en: "Area", zh: "面积", units: [
    ["hectare", "ha", "Hectares", "公顷", 10000],
    ["acre", "ac", "Acres", "英亩", "4046.8564224"],
    ["square-foot", "ft²", "Square feet", "平方英尺", "0.09290304"],
    ["square-meter", "m²", "Square meters", "平方米", 1],
    ["square-centimeter", "cm²", "Square centimeters", "平方厘米", "0.0001"],
    ["square-millimeter", "mm²", "Square millimeters", "平方毫米", "0.000001"],
  ] },
  { key: "volume", en: "Volume", zh: "体积", units: [
    ["cubic-meter", "m³", "Cubic meters", "立方米", 1000],
    ["gallon", "gal", "US gallons", "美制加仑", "3.785412"],
    ["litre", "L", "Liters", "升", 1],
    ["quart", "qt", "US quarts", "美制夸脱", "0.9463529"],
    ["pint", "pt", "US pints", "美制品脱", "0.4731765"],
    ["cup", "cup", "Metric cups", "公制杯", "0.25"],
    ["millilitre", "mL", "Milliliters", "毫升", "0.001"],
    ["microlitre", "μL", "Microliters", "微升", "0.000001"],
  ] },
  { key: "mass", en: "Mass", zh: "质量", units: [
    ["tonne", "t", "Tonnes", "吨", 1000],
    ["kilogram", "kg", "Kilograms", "千克", 1],
    ["pound", "lb", "Pounds", "磅", "0.45359237"],
    ["ounce", "oz", "Ounces", "盎司", "0.02834952"],
    ["gram", "g", "Grams", "克", "0.001"],
    ["stone", "st", "Stone", "英石", "6.350293"],
  ] },
  { key: "duration", en: "Duration", zh: "时长", units: [
    ["century", "century", "Centuries", "世纪", "3155760000"],
    ["decade", "decade", "Decades", "十年", "315576000"],
    ["year", "yr", "Years", "年", 31557600],
    ["month", "mo", "Months", "月", 2629800],
    ["week", "wk", "Weeks", "周", 604800],
    ["day", "d", "Days", "日", 86400],
    ["hour", "h", "Hours", "小时", 3600],
    ["minute", "min", "Minutes", "分钟", 60],
    ["second", "s", "Seconds", "秒", 1],
    ["millisecond", "ms", "Milliseconds", "毫秒", "0.001"],
    ["microsecond", "μs", "Microseconds", "微秒", "0.000001"],
  ] },
  { key: "frequency", en: "Frequency", zh: "频率", units: [
    ["hertz", "Hz", "Hertz", "赫兹", 1],
    ["kilohertz", "kHz", "Kilohertz", "千赫兹", 1000],
    ["megahertz", "MHz", "Megahertz", "兆赫兹", 1000000],
    ["gigahertz", "GHz", "Gigahertz", "吉赫兹", 1000000000],
    ["terahertz", "THz", "Terahertz", "太赫兹", "1000000000000"],
  ] },
  { key: "temperature", en: "Temperature", zh: "温度", units: [
    ["celsius", "°C", "Celsius", "摄氏度", 1, 1, "273.15"],
    ["fahrenheit", "°F", "Fahrenheit", "华氏度", 5, 9, "459.67"],
    ["kelvin", "K", "Kelvin", "开尔文", 1],
    ["rankine", "°R", "Rankine", "兰氏度", 5, 9],
  ] },
  { key: "storage", en: "Digital storage", zh: "数字存储", units: storageUnits() },
];

export function convertUnits(value: Decimal, from: string, to: string): Decimal {
  const group = unitGroups.find(({ units }) => units.some(([id]) => id === from));
  const source = group?.units.find(([id]) => id === from);
  const target = group?.units.find(([id]) => id === to);
  if (!source || !target) throw new CalculationError("incompatible-units");
  if (source === target) return value;
  const [, , , , fromScale, fromDivisor = 1, fromOffset = 0] = source;
  const [, , , , toScale, toDivisor = 1, toOffset = 0] = target;
  return value.plus(fromOffset).times(fromScale).times(toDivisor).div(fromDivisor).div(toScale).minus(toOffset);
}

function matchesUnit([key, symbol, en]: Unit, text: string) {
  return key === text || symbol === text || en.toLowerCase() === text.toLowerCase();
}

export function conversionExpression(input: string): { expression: string; from: string; to: string } | undefined {
  const inToken = /\s+in\s+/gi;
  const separator = [...input.matchAll(inToken)].at(-1);
  if (!separator) return undefined;
  const left = input.slice(0, separator.index).trimEnd();
  const name = input.slice(separator.index + separator[0].length).trim();
  const sourcePattern = /^(.+?)[\s]*(\s+[\p{L}°μ].*|[\p{L}°μ][\p{L}°μ/²³ ]*)$/u;
  const match = sourcePattern.exec(left);
  if (!match) return undefined;
  const [, expression, sourceName] = match;
  for (const group of unitGroups) {
    const from = group.units.find((unit) => matchesUnit(unit, sourceName.trim()));
    const to = group.units.find((unit) => matchesUnit(unit, name));
    if (from && to) return { expression, from: from[0], to: to[0] };
  }
  throw new CalculationError("incompatible-units", separator.index);
}
