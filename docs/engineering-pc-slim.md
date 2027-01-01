# PC 端 2.0.0 迁移工程要点

## 1. 目标与约束

- 目标：降低 PC 发布包体积，支持旧版平滑升级，重要数据独立存放到当前用户文档专用目录。
- 非目标：不改动核心业务规则、整体 UI 或安卓/iOS 端。
- 硬约束：旧更新器已随 1.1.17 发布在用户机器上，校验规则不可远程修改；第一跳沿用原包结构与 `version.json`；第二跳自行校验；复用已安装 CA，抽卡记录、账号绑定与偏好不得丢失。

## 2. 最终方案

- **1.1.18 桥接版**：仍为 Python/PyInstaller，保留旧目录结构、`_internal/version.json` 与 `version_url`，满足旧更新器校验；启动自检后自动拉起第二跳。第二跳失败、暂停或离线时仍可正常使用桥接版。
- **2.0.0 原生版**：Rust + Tao + Wry（系统 WebView2）复用现有 Vue 前端与业务数据，单文件 EXE（`package_format=3`，静态链接 WebView2Loader，版本/渠道/build 编译进 EXE）。ZIP 约 3.17 MB（旧包约 26 MB）。
- **升级路线**：`1.1.17 及更早 → 1.1.18（bridge / build 10118）→ 自动 2.0.0（stable / build 20000）`；新用户直接安装 2.0.0；2.0.0 及以后只读 `latest`，不再经过桥接版。
- **手动回滚已移除**：保留自动回滚、启动恢复与 RunOnce 重试；`get_update_status.can_rollback` 固定为 `false`，`rolled_back` 仅表示已发生的自动恢复。

## 3. 数据与迁移

- 重要数据根目录：当前用户文档已知文件夹下的 `gf2gacha_XKL/`（`records/`、`certs/`、`localdata/community.json`、`settings/`），按 FOLDERID_Documents 解析，不拼接用户名。
- 日志、缓存、更新事务：`%LOCALAPPDATA%\gf2gacha_XKL\`（`logs/`、`cache/`、`updates/`）。
- 迁移：从同安装目录 `_internal/records`（其次 `records`）、`_internal/certs`/`certs`、旧 `community.json` 复制到文档目录；跳过同名、损坏与链接，保留源文件；证书核对指纹/密钥匹配，不覆盖不匹配的另一套 CA；社区令牌以 DPAPI 当前用户加密；重复执行幂等，冲突默认保留双方。
- 迁移事务：先检查源/目标/备份目录权限与磁盘空间、拒绝越界与重解析点；暂存区复制并做 SHA256/语义校验；同卷提交、记录备份与变更、写完成标记；中断按事务日志继续或撤销；健康检查通过前禁止业务写入，失败恢复旧程序与旧数据。

## 4. 更新协议

- 单清单 `version.json` 双入口：顶层描述桥接版（1.1.18），`latest` 描述原生稳定版（2.0.0，`package_format=3`）。旧客户端只看顶层；桥接版与原生版只看 `latest`。
- 签名：`key_id=pc-1`，Ed25519 覆盖除 `signature` 外的规范化 JSON（递归排序键、紧凑 UTF-8、保留中文）；客户端内置独立公钥 `pc-1.pub`；私钥离线保管、不入仓库。
- 校验：拒绝篡改、重复键、旧/回放 revision、暂停、错误来源、降级、未递增 build 与异常包内容；记录已接受最高 revision；暂停清单也要保存 revision 并在切换前复核。
- 发布：两包使用不可变地址，先上传包并回读核对大小/SHA-256，最后上传签名清单；暂停用更高 revision 且 `latest.enabled=false`。

## 5. 启动确认与故障恢复

- 第一跳：桥接版启动时离线自检核心模块、前端资源、运行库、数据目录与独立更新器，通过后才写 `phase=ok`；失败不得误报成功。
- 第二跳：事务状态 `downloading → verified → backed_up → installing → switched → health_check → committed`（失败自动回滚为 `rolled_back`）；每次事务独立 `txn_id`，备份映射与每步结果落盘 `updates/<txn>/journal.json`；回执必须匹配事务 ID、目标版本/build 且未超时（默认 90 秒），过期或错误 build 回执不得提交。
- 自动恢复：切换后健康检查失败/超时/崩溃自动还原备份并核对摘要；启动时由 `--native-recover`（RunOnce 登记 `gf2gacha_XKL_recovery`，仅清理本事务登记）按日志与备份记录严格校验后恢复；依据不足或还原失败保留备份、恢复副本与诊断并返回非零，可重试。
- 终态收尾：worker 与恢复入口统一 `finalize_terminal`，核对安装文件 → 写 `journal.json` 终态 → 同步 `updates/current.json` → 同步 `logs/update_state.json`（`finalized=true`）→ 才清理备份/恢复副本/RunOnce；提交后对外为 `ok`，自动恢复后为 `rolled_back`；已确认提交的新版不因后续写入失败回退；已恢复终态不重复替换；其他事务状态、索引与登记保持不变。
- 旧版兼容：仅当 `package.json` 为严格格式 2、字段/文件集合（EXE+DLL）/旧 DLL 摘要均匹配时，才把 `WebView2Loader.dll` 与 `package.json` 纳入备份并清理；其余同名用户文件保留。

## 6. 接口与兼容

- 原 `main.py` 44 项 JS 接口移除 `rollback_update` 后为 43 项，覆盖见[接口对照表](rust-api-matrix.md)。抓包代理只拦截 `gf2-gacha-record.sunborngame.com`，复用旧 CA，系统代理带崩溃看门狗恢复。
- 旧更新器硬性要求（EXE ≥5 MB、`_internal/version.json` 版本一致、前端/后端/Python 运行时标记、`updater.exe`、≥80 文件、`_internal` ≥15 MB）仅第一跳桥接包需要继续满足；原生单文件包不受此限制。

## 7. 验收与结果

- 自动化：Rust 41 项单测（`test-core.ps1` 另 14 项 core）、`verify.ps1` 单文件冒烟（4 次抽数 1/50000×3，代理不变）、恢复套件 `tools/test_native_recovery.py` 156 项、worker 终态故障注入 `tools/test_native_update_terminal.py` 165 项、两跳/自更新/桥接恢复场景、10 个 Python 回归文件与预检均通过；结果与命令见[交付说明](pc-bridge-delivery.md#verification)。
- 发布：2027-01-02 已发布——源码 `f8093d4` 推送 `origin/main`；R2 上传两包与 `version.json`（revision 6）；GitHub Release [v2.0.0](https://github.com/HeiK-Nymph/gf2gacha_XKL/releases/tag/v2.0.0) 发布；详见[交付说明](pc-bridge-delivery.md)。
- 未验证：真实用户机升级与真实 Documents 迁移、真实重启登录触发 RunOnce、WebView2 缺失、Documents 重定向/磁盘不足、公告离线/弹窗、文件对话框取消、窗口最小化/最大化、原生界面点击检查更新/立即更新、真实域名下的客户端两跳升级/检查更新实机复测（发布物已做公网回读校验）；见[剩余事项](pc-bridge-delivery.md#recheck)。
