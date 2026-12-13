# 桌面端改版决策记录（2026-10-25）

来源：需求拷打会（grill），参与者：项目作者 + ZCode。
状态标记：✅ 已定 ｜ ⏳ 待定。

## ✅ 已定

### D1 「企业级」的定义
**决定：本轮「企业级改造」= 前端 UI 观感改版**，对齐专业桌面应用的质感。日志升级、CI、代码签名、设置框架、i18n 等工程维度本轮不做。
**理由：** 作者明确「想让前端样式变得跟企业级应用一样，至于其他的先不管」。

### D2 技术栈保留
**决定：保留 Python + pywebview + Vue3 + mitmproxy，不换栈。**
**理由：** 抓包链、更新器、协议解析、成堆测试全在 Python 侧；换栈零新用户价值。

### D3 页面结构
**决定：改侧边导航多视图**（总览 = 三~五列卡池；工具 = 证书、日志/运行状态、更新、导出钥匙），顶栏瘦身只留全局状态与当前记录选择。
**理由：** 现顶栏塞 9 个按钮，是观感老旧的主要来源；侧栏结构也是「专业应用」骨架感的关键。

### D4 视觉基调
**决定：暗色底 + 金色低饱和强调**，与安卓端、小程序的「暗金屏」一脉相承，三端品牌统一。
**理由：** 公告弹窗已有「纸感 + 金」自创语言，证明项目有品牌雏形；顺着既有品牌走而非发明新视觉。

### D5 移除 Element Plus，全手写
**决定：去掉 element-plus 依赖（含 @element-plus/icons-vue），组件与设计 token 全手写，以「成果优秀 + 应用体积最小」为优先。**
**理由：** 作者点名体积优先并授权全手写；当前 EP 全量引入体积大；页面规模（单页 + 少量弹窗）手写完全可控。
**约束：** 必须替换所有 EP 用点：ElMessage / ElMessageBox（toast、confirm 自研）、el-select（记录选择）、el-dialog（分享/更新提示/日志/公告）、el-checkbox、el-image 预览（公告图）、el-button、el-row/col（改 CSS grid）、3 个图标（内联 SVG）。
**更新兼容：** 更新器整包替换 `_internal`，前端 dist 变化不影响更新链路；记录 JSON 格式不动；`make_release.py` 发布自检继续校验前端产物存在。旧版用户正常升级无障碍。

### D6 钥匙导出（XKL1）桌面端实现
**决定：**
- 格式照抄安卓 `MiniProgramKey.kt`：`XKL1.` + base64url(JSON `{version:1, uid, credential, game_channel_id}`)，URL_SAFE、无 padding。
- 凭证来源：`json/latest_request.json` 的 Authorization 头。
- 核验照抄安卓全分支：先用**记录接口**核验凭证有效性（官服再 account/info 核对 UID 一致；B 服跳过 account/info，即提交 `4ac803d` 的结论）；核验期间 UID 变化要防串号。
- token payload 解出 `expires`，导出前显示过期时间；过期引导用户开游戏重开「招募 · 访问详情」重新抓包，不做静默降级。
- 钥匙不落盘、不进日志；导出动作 = 用户点按钮复制到剪贴板（Windows 无敏感剪贴板标记，靠显式操作 + 过期警示兜底）。
- 小程序端零改动（import 页 placeholder 已预留「电脑导出」文案，只认粘贴）。

**理由：** 协议坑已被安卓端踩平（`IMPORT_KEY_PROTOCOL.md` 是权威契约），照抄零风险。

### D7 交付编排
**决定：钥匙导出后端先行**（`backend/key_export.py` + pywebview 桥接白名单 + 测试，可独立验证）；**前端界面随 UI 改版用新风格一次画完**，避免样式写两遍。总交付 = 新 UI 与钥匙导出同版上线。
**理由：** 作者确认「后端先行，UI 随改版」。

## ⏳ 待定 / 顺带事项

- **gachaImport 内置 ssr.json 漂移**：小程序云函数内置字典落后源 12 把五星武器（10-13 vs 10-16），这批武器不计五星。修法：跑 `sync_embedded_manifests` + 微信开发者工具重部署云函数。待作者点头。
- **窗口可缩放**：现为 1200×800 固定（`resizable=False`），侧栏布局是否顺势放开缩放，改版时定。
- 记录明细是否独立成视图：当前卡池卡片自带分页，暂不拆，改版时视空间再定。

## 落地记录（2026-10-25 实施补充）

- **D3/D4/D5 已实施**：侧栏壳子（总览/工具）+ 暗金外壳；Element Plus 与 @element-plus/icons-vue、未使用的 axios/qs 全部移除。手写组件层在 `frontend/src/ui/`（按钮/弹窗/toast/confirm/下拉/勾选/灯箱/图标 9 个文件），设计 token 在 `src/styles/tokens.css`（金色取自公告弹窗既有品牌色 #d9a441）。**前端构建产物从 1541KB（1.1.8 发布包实测）降到 344KB**（JS gzip 93KB，约 -78%）。
- 卡池卡片（GachaItem）保持浅色纸面（#fbfaf6 暖白 + 金描边，与公告弹窗同材质），浅色内容卡浮于暗色画布上；分享截图（白底 html2canvas）样式不受影响。
- **D6 已实施**（`backend/key_export.py` + `main.py` 桥接 + `test_key_export.py` 12 项测试）。实现中确认的补充细节：
  - access_token payload 只有 openid/expires/is_guest/tinx、**没有 uid**（协议文档 §6），PC 端又没有登录能力，所以 **B服（渠道 6）导出必须由用户在界面补填游戏 UID**（小程序端对 B服钥匙同样无法复核 UID，信任级别等价）；官服 UID 由 account/info 核对。
  - 渠道判定：读捕获请求 query params 里的 `game_channel_id`（params 缺失时看 body，认不出按官服）。
  - 防串号：核验完成后与复制前都复查捕获文件的 Authorization 是否仍是同一份（对应安卓 matchingAccount）。
  - 钥匙只在「复制」动作里现算并写 Win32 剪贴板（ctypes，无新依赖）：不落盘、不进日志、不回传前端 JS。核验通过的暂存只存内存，程序退出即消失。
  - 钥匙导出 UI 在「工具」页：状态预览（捕获/渠道/过期时间）→ 生成导出钥匙（记录接口核验）→ 确认弹窗 → 复制。
- `tools/verify_desktop_lifecycle.py` 的 toast 断言已从 `.el-message` 适配为自研 `.app-toast`；真窗口回归三场景（loading / early-close / fresh-data）全部通过。
- 窗口仍为 1200×800 固定，缩放维持待定。

## 第二轮：前端整体重写（2026-12-04）

上一轮落地后实际观感与 D4 的「暗色底 + 暗金」并不一致，遗留问题在这次重写里一并解决。

### 改了什么

- **材质统一（修正 D4 落地偏差）**：旧实现是「深色外壳 + 浅色纸面卡池卡 + 深色统计卡」三套材质并存，
  强调色用的是信号橙 `#ef642f` 而不是 D4 定的金。现在全应用一套暗色石墨四层表面
  （canvas / panel / raised / overlay）+ 暗金 `#d9a441`，与安卓 / 小程序「暗金屏」对齐。
- **字号下限 11px**：旧版大量 7.5px / 8.5px 技术标签，缩放后基本不可读。
- **App.vue 2637 行拆开**：外壳 + `views/`（总览 / 工具 / 社区）+ `components/` + `composables/` + `ui/`。
- **派生数据收成单一数据源**（`stores/poolStats.js`）：旧版 `App.vue` 的 `analyticsPools` /
  `overviewStats` 与 `GachaItem` 各自展平排序统计一遍，主界面 5 个池卡 + 离屏分享容器 5 个池卡
  = 同一份数据算 10 遍；现在全应用算一次共享。记录 store 改 `shallowRef`，避免几千条记录被深层代理。
- **分享容器按需挂载**：以前常驻 5 个池卡只为预热图标；现在预热直接用派生数据算出的地址，
  容器只在点「分享」后挂载。
- **去掉无限循环的条形图条纹动画**（几百行同时重绘），改静态色条。

### 新增能力

- 捕获链路三步引导（代理 → 捕获 → 更新），未就绪时在总览顶部整块提示 —— 旧版要跳到工具页才知道为什么更新失败。
- 卡池卡片：搜索五星名称、点击行查看获取时间 / 花费 / 歪、默认只渲染前 6 条 +「展开全部」。
- 恢复「导出 / 导入记录」入口（README 一直写着，但上一轮 UI 里没有）。
- 启动时自动恢复上次查看的记录（旧版每次开都要手动选一次）。
- 全局快捷键 `Alt+1/2/3` 切视图、`Alt+U` 更新、`Alt+S` 分享、`Alt+R` 记录管理、`/` 搜索。
- 分辨率适配：`auto-fit` 网格 + 容器查询，1024→2560 实测无横向溢出；≤1180px 侧栏收成图标条。

### 后端契约（未改动，重写时逐条守住）

`tools/verify_desktop_lifecycle.py` 与 `tools/verify_gacha_layout.py` 是硬约束，四个点不能破：

1. `.screenshot-container` 必须在分享时存在且其中的 `<img>` 可见（后端用 `img.offsetParent` 过滤）；
2. `window.html2canvas` 必须挂在全局；
3. `.loading-overlay` 启动后必须消失；
4. 启动完成时**恰好一条** `.app-toast.success`（文案含「正在使用最新五星数据」）—— toast 做了同类型同文案去重 + 4 条上限来保证。

### 守卫补强

- `test_frontend_refs.py` 原来只扫 `App.vue` + `components/`，且按**第一个** `</template>` 切分 ——
  模板里的 `<template #footer>` 会让它把后半截模板当成脚本，那部分引用完全漏检。
  现在：扫 `src` 下全部 `.vue`、取 `<script` 前最后一个 `</template>`、识别 props 键名与解构绑定、
  先剥离字符串与注释（否则 CSS 选择器里的 `not(` 和 props 行尾注释会误判），
  并新增「模板用到的组件标签必须已导入」检查 —— 漏 import 时 Vue 不报错，
  只会把 `<AppDialog>` 当未知元素渲染出来（表现为弹窗内容飘在页面上、没有遮罩）。
- 三个新检查都做过反向验证（注入回归 → 确认能报出来 → 还原）。

### 验证口径

`npm run build` / `npm run test` / `python test_frontend_refs.py` /
`python tools/verify_gacha_layout.py` / `python tools/verify_desktop_lifecycle.py` 全绿；
另用 playwright 在 1024×768、1280×800、1440×900、1920×1080、2560×1440 跑布局断言
（无横向溢出、池卡等宽、指标卡不被拉伸、点击行能展开详情、无 <11px 正文）并截图人工复核。
