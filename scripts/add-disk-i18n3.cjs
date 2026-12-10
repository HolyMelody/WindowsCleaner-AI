// 补「精算中」提示
const fs = require("fs");
const path = require("path");
const dir = path.join(__dirname, "..", "src", "i18n", "locales");

const texts = {
  "zh-CN": "正在精确统计…（首屏数字先看个大概，这一遍跑完会自动替换）",
  "en-US": "Counting precisely… (the first numbers are a quick estimate; they update when this pass finishes)",
  "ja-JP": "正確に集計中…（最初の数字は概算です。完了すると置き換わります）",
  "ru-RU": "Идёт точный подсчёт… (первые цифры приблизительные, они обновятся после завершения)",
};

for (const [locale, text] of Object.entries(texts)) {
  const file = path.join(dir, `${locale}.json`);
  const json = JSON.parse(fs.readFileSync(file, "utf8"));
  json.customClean.disk.deepRunning = text;
  fs.writeFileSync(file, JSON.stringify(json, null, 2) + "\n", "utf8");
  console.log(`ok ${locale}`);
}