# Norma 可交互原型（已全部归档）

> **注意：本目录全部历史原型已于 2026-12-31 归档至 `archive/`，仅作历史参考，不得作为当前产品设计或实现依据。**

## 归档清单（`docs/prototypes/archive/`）

### 幕僚 / 大脑类
- `archive/norma-staff-mode/` — 旧版三栏幕僚原型
- `archive/norma-staff-material/` — Material 风格幕僚原型
- `archive/norma-brain/` — ACP 后台大脑与语音汇报原型
- `archive/brain-readable-cards/` — 大脑可读卡片原型
- `archive/norma-assistant/` — 助理与 WebGL Orb 原型（`scripts/generate-norma-orb-frames.cjs` 引用）

### 桌面交互 / 动效 / 主题
- `archive/island-2/` — 灵动岛原型
- `archive/norma-command-dock-2026-10-01/` — Command Dock 原型
- `archive/norma-desktop-companion/` — 桌宠伴侣原型
- `archive/right-drawer/` — 右侧抽屉标签原型
- `archive/agent-card-run-effects/` — Agent 卡片运行特效原型
- `archive/dispatch-effects/` — 派发特效时间轴原型
- `archive/settings-effects/` — 设置特效原型
- `archive/dark-theme-lab/` — 深色主题实验页

### 语音设置
- `archive/voice-settings/` — 语音设置原型
- `archive/voice-command-settings/` — 语音指令设置原型

### iOS / 实时指挥台
- `archive/2026-12-31-norma-ios-workspace/` — iOS 想法与工作空间原型（含旧 `norma-ios.html` 跳转页）
- `archive/2026-12-31-norma-realtime/` — 实时虚拟人指挥台原型及频道模型（`scripts/check-norma-realtime-prototype.cjs` 引用）
- `archive/2026-09-06-norma-ios/` — v28 手机工作台（早期归档）
- `archive/2026-09-25-norma-realtime/` — 实时指挥台早期快照（早期归档）
- `archive/2026-09-28-norma-ios-workspace/` — 旧版九屏工作空间原型（早期归档）

## 保留的验证脚本

```bash
node scripts/check-norma-realtime-prototype.cjs
node scripts/check-norma-mobile-prototype.cjs
```

测试依赖仍由本目录 `package.json` 与 `package-lock.json` 管理，配套素材位于 `assets/`，测试脚本位于 `tests/`。原 `npm test` 指向的 Playwright 浏览器用例已随归档停用，历史无头逻辑校验脚本保留如下。
