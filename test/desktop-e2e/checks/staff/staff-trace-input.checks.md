# 幕僚执行流与长表格输入

使用 `bash scripts/desktop-e2e.sh staff-trace-input --visual`。固定 1440 × 870 窗口、三个项目、两张各 12 行的表格和 120 条工具执行记录。

- 查看 `trace-input.png`，中栏仍有可读的表格，草稿为 `abcdefghijklmnopqrstuvwx`，24 个字符无遗漏、无乱序。
- 右侧执行流最新一条为 Step 120，工具详情在抽屉中裁剪，不遮挡补充指令框。
- 查看 `trace-scroll.png`，滚过超高首行后出现 Step 119，表格和草稿仍在。
- 对比同机同构建配置的 `TRACE_INPUT_SECONDS`。每个字符驱动固定等待 60 ms，共 1.44 秒。总耗时含驱动通信，不等同于单帧延迟。
