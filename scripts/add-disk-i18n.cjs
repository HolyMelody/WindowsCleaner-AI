// 一次性脚本：给四份语言包补 C 盘面板的文案（保留原有格式与顺序）
const fs = require("fs");
const path = require("path");

const dir = path.join(__dirname, "..", "src", "i18n", "locales");

const blocks = {
  "zh-CN": {
    nav: "C 盘空间",
    disk: {
      title: "C 盘空间",
      subtitle: "先看清谁在占地方，再决定删什么、搬什么。这一页全部只读，不会动任何文件。",
      refresh: "重新体检",
      usedOf: "已用 {{used}} / 共 {{total}}（{{percent}}%）",
      free: "可用 {{free}}",
      topTitle: "空间都去哪了",
      topNote: "按目录汇总。超过 2.5 秒没数完的会标「未数完」，数字偏小，但界面不会卡住。",
      partial: "未数完",
      open: "在资源管理器里打开",
      relocateTitle: "能整体搬走的",
      relocateNote: "搬走不占 C 盘，也不影响使用。系统文件夹和微信、QQ 请用各自设置里的迁移，别手动搬。",
      goMigrate: "去迁移",
      defaultsTitle: "装在别的盘、数据却写回 C 盘的软件",
      defaultsNote: "这些工具默认把缓存和模型放在 C 盘。改一个环境变量或配置，之后的新数据就落到别的盘；已有数据要先搬再改。",
      copy: "复制",
      copyCommand: "复制迁移命令",
      copied: "已复制",
      reportOnlyTitle: "只报告，不建议清",
      reportOnlyNote: "删了要重新下载，或者会让软件修复安装失败。知道它占多少就够了，别为了让数字好看去删。",
      reportOnlyTag: "不要清",
      none: "这台机器上没有发现这一项",
      elapsed: "体检耗时 {{ms}} 毫秒",
    },
  },
  "en-US": {
    nav: "C: Drive",
    disk: {
      title: "C: drive space",
      subtitle: "See what is taking the room first, then decide what to clean or move. This page is read-only.",
      refresh: "Rescan",
      usedOf: "{{used}} used of {{total}} ({{percent}}%)",
      free: "{{free}} free",
      topTitle: "Where the space went",
      topNote: "Sizes are per folder. Anything not counted within 2.5 s is tagged partial: the figure is low, but the panel never freezes.",
      partial: "partial",
      open: "Open in Explorer",
      relocateTitle: "Can be relocated",
      relocateNote: "Moving these frees C: without breaking anything. For system folders and WeChat/QQ, use the migration inside their own settings instead of moving folders by hand.",
      goMigrate: "Migrate",
      defaultsTitle: "Installed elsewhere, data still written to C:",
      defaultsNote: "These tools keep caches and models on C: by default. One environment variable or config line sends future data to another drive; move the existing data first.",
      copy: "Copy",
      copyCommand: "Copy migration command",
      copied: "Copied",
      reportOnlyTitle: "Report only — do not clean",
      reportOnlyNote: "Deleting these means re-downloading or breaking repair installs. Knowing the size is enough; do not delete them to make the number look better.",
      reportOnlyTag: "keep",
      none: "Nothing found in this category",
      elapsed: "Scan took {{ms}} ms",
    },
  },
  "ja-JP": {
    nav: "C ドライブ",
    disk: {
      title: "C ドライブの容量",
      subtitle: "まず何が場所を取っているかを見てから、消すか移すかを決めます。この画面は読み取り専用です。",
      refresh: "再スキャン",
      usedOf: "{{total}} 中 {{used}} 使用（{{percent}}%）",
      free: "空き {{free}}",
      topTitle: "容量の行き先",
      topNote: "フォルダー単位の合計です。2.5 秒で数え終わらないものは「未集計」と表示され、数字は少なめになりますが画面は固まりません。",
      partial: "未集計",
      open: "エクスプローラーで開く",
      relocateTitle: "まとめて移せるもの",
      relocateNote: "移しても C ドライブを圧迫せず、動作にも影響しません。システムフォルダーと WeChat／QQ は各設定の移行機能を使ってください。",
      goMigrate: "移行へ",
      defaultsTitle: "別ドライブに入れたのにデータが C に戻るソフト",
      defaultsNote: "これらのツールは既定でキャッシュとモデルを C に置きます。環境変数か設定を一行変えれば今後のデータは別ドライブへ。既存データは先に移してください。",
      copy: "コピー",
      copyCommand: "移行コマンドをコピー",
      copied: "コピー済み",
      reportOnlyTitle: "報告のみ・削除非推奨",
      reportOnlyNote: "削除すると再ダウンロードが必要になったり、修復インストールが壊れたりします。容量の確認までにとどめてください。",
      reportOnlyTag: "消さない",
      none: "この項目は見つかりませんでした",
      elapsed: "スキャン時間 {{ms}} ミリ秒",
    },
  },
  "ru-RU": {
    nav: "Диск C",
    disk: {
      title: "Место на диске C",
      subtitle: "Сначала посмотрите, что занимает место, и только потом решайте, что удалить или перенести. Эта страница только читает данные.",
      refresh: "Обновить",
      usedOf: "занято {{used}} из {{total}} ({{percent}}%)",
      free: "свободно {{free}}",
      topTitle: "Куда ушло место",
      topNote: "Размеры по папкам. Если подсчёт не уложился в 2,5 с, стоит метка «частично»: цифра занижена, но интерфейс не зависает.",
      partial: "частично",
      open: "Открыть в Проводнике",
      relocateTitle: "Можно перенести целиком",
      relocateNote: "Перенос освобождает C: и ничего не ломает. Системные папки и WeChat/QQ переносите через их собственные настройки.",
      goMigrate: "К переносу",
      defaultsTitle: "Установлены не на C:, но данные пишут на C:",
      defaultsNote: "Эти инструменты по умолчанию держат кэш и модели на C:. Одна переменная окружения или строка конфигурации перенаправит новые данные; существующие нужно сначала перенести.",
      copy: "Копировать",
      copyCommand: "Копировать команду переноса",
      copied: "Скопировано",
      reportOnlyTitle: "Только отчёт — не удалять",
      reportOnlyNote: "После удаления придётся скачивать заново или сломается восстановление установки. Размер посмотреть можно, удалять ради красивой цифры — нет.",
      reportOnlyTag: "не удалять",
      none: "В этой категории ничего не найдено",
      elapsed: "Сканирование заняло {{ms}} мс",
    },
  },
};

for (const [locale, payload] of Object.entries(blocks)) {
  const file = path.join(dir, `${locale}.json`);
  const json = JSON.parse(fs.readFileSync(file, "utf8"));
  const cc = json.customClean;
  if (!cc) throw new Error(`customClean missing in ${locale}`);

  // nav 里插到 general 后面，保持「常规清理 / C 盘空间 / 定期 / 高级 / 搬家」的顺序
  const nav = cc.nav || (cc.nav = {});
  const rebuiltNav = {};
  for (const [key, value] of Object.entries(nav)) {
    rebuiltNav[key] = value;
    if (key === "general") rebuiltNav.disk = payload.nav;
  }
  if (!rebuiltNav.disk) rebuiltNav.disk = payload.nav;
  cc.nav = rebuiltNav;
  cc.disk = payload.disk;

  fs.writeFileSync(file, JSON.stringify(json, null, 2) + "\n", "utf8");
  console.log(`ok ${locale}`);
}