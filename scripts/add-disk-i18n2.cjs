// 补「系统默认安装位置」两段文案
const fs = require("fs");
const path = require("path");
const dir = path.join(__dirname, "..", "src", "i18n", "locales");

const texts = {
  "zh-CN": {
    installTitle: "系统默认安装位置",
    installNote: "新装软件默认装到这里。若还在 C 盘，可以改注册表把默认目录换到别的盘——只对之后新装的软件生效，已装好的不会自动搬走，需要管理员权限并重启。",
  },
  "en-US": {
    installTitle: "Default install location",
    installNote: "New software installs here by default. If it is still on C:, the registry value can point it to another drive — this only affects future installs, existing software stays put, and it needs administrator rights plus a reboot.",
  },
  "ja-JP": {
    installTitle: "既定のインストール先",
    installNote: "新しいソフトはここにインストールされます。C ドライブのままなら、レジストリで別ドライブに向けられます。以後のインストールにのみ有効で、既存のソフトは移動しません。管理者権限と再起動が必要です。",
  },
  "ru-RU": {
    installTitle: "Папка установки по умолчанию",
    installNote: "Сюда устанавливаются новые программы. Если это C:, путь можно перенаправить в реестре на другой диск — но только для будущих установок, уже установленные программы останутся на месте. Нужны права администратора и перезагрузка.",
  },
};

for (const [locale, extra] of Object.entries(texts)) {
  const file = path.join(dir, `${locale}.json`);
  const json = JSON.parse(fs.readFileSync(file, "utf8"));
  Object.assign(json.customClean.disk, extra);
  fs.writeFileSync(file, JSON.stringify(json, null, 2) + "\n", "utf8");
  console.log(`ok ${locale}`);
}