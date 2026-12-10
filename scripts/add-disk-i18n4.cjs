const fs = require("fs");
const path = require("path");
const dir = path.join(__dirname, "..", "src", "i18n", "locales");

const texts = {
  "zh-CN": {
    cached: "这份数字是 {{minutes}} 分钟前的，点右上「重新体检」可以立刻重算",
    quick: "这是快速估算，精算结果稍后自动替换；点「重新体检」随时重来",
  },
  "en-US": {
    cached: "Measured {{minutes}} min ago. Hit Rescan to measure again now.",
    quick: "Quick estimate — the precise pass replaces it shortly. Rescan any time.",
  },
  "ja-JP": {
    cached: "この数字は {{minutes}} 分前のものです。右上の「再スキャン」で今すぐ測り直せます。",
    quick: "これは概算です。まもなく正確な結果に置き換わります。「再スキャン」でいつでもやり直せます。",
  },
  "ru-RU": {
    cached: "Данные {{minutes}} мин назад. Нажмите «Обновить», чтобы пересчитать.",
    quick: "Это быстрая оценка — точные цифры заменят её чуть позже. «Обновить» перезапускает подсчёт.",
  },
};

for (const [locale, extra] of Object.entries(texts)) {
  const file = path.join(dir, `${locale}.json`);
  const json = JSON.parse(fs.readFileSync(file, "utf8"));
  Object.assign(json.customClean.disk, extra);
  fs.writeFileSync(file, JSON.stringify(json, null, 2) + "\n", "utf8");
  console.log(`ok ${locale}`);
}