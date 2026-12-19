# 分屏快捷键快速创建智能卡片

运行 `bash scripts/desktop-e2e.sh canvas-split-shortcuts --visual`，逐一查看原图。

- `picker-right.png` 中文墨黑，`⌘R` 在画布右半区弹出主题强调色半透明分屏预览槽和选卡浮层，方向按钮显示 `向右分屏 ⌘R` / `向下分屏 ⌘⇧R`，含终端、Claude、Codex 与 `1·⌘1 / 2·⌘2 / 3·⌘3` 提示，行高整齐无裁切露头。
- `picker-down.png` 按 `⌘⇧R` 后预览槽与选卡浮层原地切换到下方半区，标题切为向下分屏。
- `right-claude.png` `⌘R → ⌘2` 左右等宽排布 Terminal 与 Claude 卡片，右侧显示 `CLAUDE BANNER`，浮层收起。
- `nested-codex.png` `⌘⇧R → 3` 形成左一右二嵌套布局，右下为 Codex 卡片并显示 `CODEX BANNER`。
- `cmd1-compat.png` 非分屏态按 `⌘1` 新增顶层终端卡片，原有左一右二分屏子树保持完整，四卡不重叠。
- `picker-en.png` 英文蓝宝石之夜下 `⌘R` 弹出英文 `Split right` 选卡浮层，双方向快捷键提示（`Split right ⌘R` / `Split down ⌘⇧R`）清晰无截断。
