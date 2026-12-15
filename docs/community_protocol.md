# 少前 2 社区（BBS）签到 / 兑换协议

> 采集时间：2026-10-28 22:27（全局抓包，Edge 156，国服账号）
> 采集工具：`tools/capture/`（临时逆向用，不进产品），原始报文在 `.runtime/capture/community-20261028-2230/flows.jsonl`（含 30 天有效的社区 JWT，不要提交）

## 1. 域名与入口

| 用途 | 地址 |
| --- | --- |
| 社区页面 | `https://gf2-bbs.exiliumgf.com` |
| 社区 API | `https://gf2-bbs-api.exiliumgf.com` |
| 图片 CDN | `community-cdn.exiliumgf.com`、`community.cdn.sunborngame.com` |
| 官方区服接口（公告/横幅） | `gf2-zoneinfo.sunborngame.com` |

页面入口会带上游戏票据：

```
GET https://gf2-bbs.exiliumgf.com/loading?token=<urlencode(游戏 access_token)>
```

页面拿到 `token` 后调 `/login/game_skip` 换成社区 JWT，再开始正常请求。

## 2. 鉴权

- 社区全部业务接口用 JWT：`Authorization: <JWT>`（HS256，有效期 30 天，payload 含 `Id`/`OpenId`/`Platform`/`exp`）。
- 换票接口：`POST /login/game_skip`，body `{"game_token": "<游戏 access_token>"}`，返回 `data.account.token`（社区 JWT）、`uid`、`platform_id`。
- 游戏 access_token 就是现有登录链路产出的 `<base64(payload)>.<签名>`（手机号+短信 / 邮箱+密码，见 `GF2_SMS_LOGIN_PROTOCOL.md` §6、§8）。
- 请求只需 `Authorization` + `Content-Type: application/json`：**没有签名、没有时间戳、没有 CSRF token**；服务端 CORS 全开（`Access-Control-Allow-Origin: *`，允许 `Authorization` 头）。
- 两种令牌相互独立：游戏 access_token 单会话（再登录即作废），社区 JWT 独立 30 天。社区 JWT 泄漏即可签到/兑换（受积分与次数上限约束），只存本机、不要回传。

## 3. 接口清单

| 方法 | 路径 | 请求体 | 关键响应 |
| --- | --- | --- | --- |
| POST | `/community/task/sign_in_record` | `{}` | **2026-12-02 起取代 `get_current_sign_in_status`**：`data.normal.today_signed` 是当日判据，另有 `normal.signed_count/total_days/next_sign_reward/days[]`（月度日历）、`data.score`、`data.now_time` |
| POST | `/community/task/common_sign_in` | `{}` | **2026-12-02 起取代 `sign_in`**：成功回整份签到记录 + `normal_success: true`；重复签到 `Code=30010`；**不返回奖励字段**，奖励看记录日历 |
| POST | `/community/task/sign_in_repair` | `{}` | 补签（每月 3 次），本工具未接入 |
| POST | `/community/task/sign_in_history` | `{}` | 历史签到记录（分页），本工具未接入 |
| GET | `/community/item/exchange_list` | – | `data.list[]`：`exchange_id`、`item_name`、`item_count`、`use_score`、`exchange_count`、`max_exchange_count`、`cycle`(day/month)、`start_time`、`end_time` |
| POST | `/community/item/exchange` | `{"exchange_id": N}` | 成功 `data={}`；失败 `Code=30011`「兑换失败」 |
| POST | `/community/member/info` | `{}` | `data.user.score`（积分）、`exp`、`level`、`game_uid`、`nick_name` |
| POST | `/community/comment/reply` | `{"topic_id": N, "content": "<p><img class=\"emoji\" ...></p>", "comment_id": 0, "comment_sub_id": 0, "code": ""}` | 发评论/发帖任务动作，成功 `Message=发布成功`、`data={}`；`1008`/`20027` 需图形验证码，`20005` 帖子不存在 |
| POST | `/login/game_skip` | `{"game_token": "..."}` | `data.account.token/uid/platform_id` |

统一信封：`{"Code": 0, "Message": "OK", "data": ...}`，`Code != 0` 时 `Message` 是中文原因。

## 4. 实测流程（2026-10-28 22:27，旧契约留存）

> 下面是旧接口（`get_current_sign_in_status` / `sign_in`）的实测记录，**2026-12-02 起这两个接口已 404**，签到改为 `sign_in_record` + `common_sign_in`，见 §7。

1. `get_current_sign_in_status` → `has_sign_in: false`
2. `sign_in` → `+40 积分`、`+55 exp`、`情报拼图 ×10`
3. `get_current_sign_in_status` → `has_sign_in: true`
4. `member/info` → `score: 540`
5. `exchange {exchange_id: 1}`（30 分）→ 成功，`score: 510`
6. `exchange {exchange_id: 2}`（30 分）→ 成功，`score: 480`
7. 重复签到探针 → `Code: 30010`；非法 `exchange_id: 9999` → `Code: 30011`

积分来源：签到 40/天（新签到规则同样是 +40 积分 + 当月日历格子里的一份道具）；兑换消耗 30~100/次。

## 5. 当前兑换项（2026-10-28）

| exchange_id | 物品 | 数量 | 需要积分 | 周期 | 上限 |
| --- | --- | --- | --- | --- | --- |
| 1 | 情报拼图 | 10 | 30 | 日 | 2 |
| 2 | 萨狄斯金 | 500 | 30 | 日 | 1 |
| 3 | 战场报告 | 500 | 30 | 日 | 1 |
| 4 | 解析图纸 | 500 | 30 | 日 | 1 |
| 5 | 基原信息核 | 1 | 100 | 月 | 1 |

`exchange_count` 是**当前周期内已兑换次数**，本地要按 `cycle` 判断重置（日/月），不能只看数字。

## 5.1 每日任务（2026-10-28 22:35 抓包）

任务列表：`GET /community/task/get_current_task_list`（鉴权），返回：

| 分组 | 任务 | 奖励 | 次数 |
| --- | --- | --- | --- |
| daily_task | 每日签到 | 单次 +55 经验，完成 1 次后 +40 积分 | 1/日（2026-12-15 新增） |
| daily_task | 发布一个评论或者帖子 | 单次 +15 经验，完成 1 次后 +40 积分 | 1/日（2026-12-15 新增） |
| daily_task | 浏览帖子 | 单次 +15 经验，完成 3 次后 +40 积分 | 3/日 |
| daily_task | 点赞帖子 | 单次 +10 经验，完成 3 次后 +40 积分 | 3/日 |
| daily_task | 分享帖子 | 完成后 +5 经验 +40 积分 | 1/日 |
| more_task | 设置个性签名 | 完成后 +20 经验 +40 积分 | 一次性 |
| more_task | 设置个性昵称 | 完成后 +20 经验 +40 积分 | 一次性 |
| more_task | 关注官方账号 | 完成后 +60 经验 +40 积分 | 3 次 |
| more_task | 增加桌面快捷方式 | 完成后 +20 经验 +40 积分 | 一次性 |

每项字段：`task_name`、`task_context`、`complete_count`、`max_complete_count`。**没有领取接口——动作即计数、达标即发奖**。

完成动作（都是 GET，带 `Authorization`）：

```
GET /community/topic/list?sort_type=1&category_id=1&query_type=1&last_tid=0&pub_time=0&reply_time=0&hot_value=0&update_time=0&is_new_mark=0
GET /community/topic/{tid}?id={tid}          # 浏览帖子（3 个不同 tid）
GET /community/topic/like/{tid}?id={tid}     # 点赞（3 个不同 tid）
GET /community/topic/share/{tid}?id={tid}    # 分享（1 次）
```

- 帖子详情返回 `is_like` / `is_favor` / `is_follow`，点赞前必须先判 `is_like == false`，否则会点成**取消点赞**。
- 实测收益：三个日常任务做完 `score 480 → 600`（+120 = 40×3）、`exp 13850 → 13930`（+80 = 15×3 + 10×3 + 5）。
- 月度签到日历 = `POST /community/task/sign_in_record`（旧的 `GET /community/task/get_month_sign_in_status` 已 404）。

### 5.2 每日任务的防错与复核（实现层）

| 风险 | 处理 |
| --- | --- |
| 帖子不存在/已删除（实测 `20005`） | ID 只取列表接口刚返回的 `topic_id`，并过滤 `status != 0` 的条目；每条动作独立 try，单条失效只跳过，不中断整步 |
| 点赞点成取消 | 列表 `is_like` 预筛 → 详情再确认未赞 → 点赞 → **重新拉详情确认 `is_like == true`**，否则记「接口成功但未生效」并换下一篇；不给自己点赞 |
| 分享没生效 | 失败自动换下一篇；以任务列表 `分享帖子` 的 `complete_count` 增长作为落地凭据 |
| 动作做了但任务没算 | 收尾再拉一次任务列表，用 before/after 判定每个任务是否真完成；未完成在步骤里标红并列出剩余次数 |

## 6. 实现（PC 端，已完成）

- `backend/community.py`：协议客户端。`ensure_account()` 本地令牌失效时自动用游戏 access_token 走 `game_skip` 重换；`one_click()` 串起 签到 → 每日任务 → 兑换，每步失败单独记录不中断后续。
- `main.py`：`get_community_status` / `bind_community` / `community_one_click` 三个 pywebview API（已加入 `_create_js_api` 白名单）。
- `frontend/src/App.vue`：侧栏第 3 项「社区」，卡片显示昵称/积分/等级/令牌有效期/签到状态、任务进度、兑换清单和最近一次执行结果；按钮 = 刷新 / 绑定社区 / 一键签到+任务+兑换。
- 令牌落盘 `localdata/community.json`（已加入 `.gitignore`），字段 `token/uid/platform_id/channel_id/exp`。
- 兑换顺序（`DEFAULT_EXCHANGE_PLAN`）：基原信息核 → 情报拼图 ×2 → 萨狄斯金 → 战场报告 → 解析图纸；先查 `exchange_list` 与 `member_info.score` 本地预判，兑换次数用完/积分不足直接跳过，不硬打 `30011`。
- 图标名称随接口返回，不写死（2026-10-28 实测：`情报拼图/萨狄斯金/战场报告/解析图纸/基原信息核`）。

### 6.1 特殊情况处理

| 情况 | 行为 |
| --- | --- |
| 今天已签到 | `sign_in_record.normal.today_signed` 先判；接口回 `30010` 也当「已签到」，步骤标 `skip`，不报错 |
| 反复点一键 | 签到/任务幂等；兑换按 `exchange_count / max_exchange_count` 预判，兑换次数用完直接跳过；同一天第二次点只会得到「都做完了」 |
| 连点并发 | `threading.Lock` 非阻塞获取，正在跑时立刻返回「上一次一键完成还在执行」，不会并发扣积分 |
| 积分不够全部兑换 | **不中断计划**：按 基原信息核 → 情报拼图×2 → 萨狄斯金 → 战场报告 → 解析图纸 顺序换到换不动为止，提示「已兑换 N 项…；积分不足，还有 M 项没换」 |
| 积分完全不够 | 不调用任何兑换接口，提示「积分不足：现有 X 分，本轮没有可兑换的」 |
| 单步失败 | 该步标 `error` 并继续后面步骤，最后 `ok = all(step != error)` |

### 6.2 手机端（XKL_android，2026-10-29）

- `data/CommunityApi.kt`：同一套协议（换票 / 签到 / 每日任务 / 兑换 / 一键）。每日任务同样带 `20005` 单条跳过、点赞三重校验（列表 `is_like` → 详情 → 点后再拉详情复核）、分享后按任务 `complete_count` 增长判定。
- `data/CommunityStore.kt`：`files/community.json`，**按账号 key 存**社区 JWT（官服=uid、B服=bili:uid），切号各用各的票，不用重新绑定。
- `ui/CommunityActivity.kt` + `res/layout/activity_community.xml`：**独立页面**（不是弹窗），左上角返回按钮与 LoginActivity 一致；内容为纵向卡片（账号 / 每日任务 / 积分兑换 / 最近一次执行），底部固定金色「一键签到 + 任务 + 兑换」大按钮，上方是「刷新状态 / 重新绑定」。
- 入口：主界面「添加账号 / 管理账号 / 分享 / 刷新」那一排上方的**金色实底大按钮「社区签到」**（50dp，`bg_btn_gold`），只对官服显示；`MainActivity.renderAccountHeader()` 按 `GameChannel.OFFICIAL` 控制可见性，B 服直接隐藏。
- 按钮语义与 PC 一致——未绑定只露「绑定社区」且一键禁用，已绑定是「刷新状态 / 重新绑定 / 一键」；首次进页面不偷偷换票，只有「绑过但过期」才自动续期。
- 已知限制：游戏 access_token 是单会话的。旧票换票时 `game_skip` 会回 `token error`，已翻译成「游戏凭证已失效：请回主界面点『刷新』重新登录，再回来绑定社区」。
- 底部安全区：`ui/InsetSupport.kt` 的 `View.applyBottomSafeInset()` 给主界面（`main_root`）、登录页（`login_root`）、社区页底部按钮区（`community_bottom`）统一加 `max(系统导航栏 inset, 16dp)` 的底部留白。实测这台模拟器隐藏了导航栏（InsetsState 里只有 STATUS_BAR，没有 NAVIGATION_BAR 源），不补这一层的话底部固定按钮会贴在屏幕上滑手势区。

## 7. 2026-12-02 签到接口迁移（404 事故）

**现象**：PC 与安卓的社区页「刷新状态」直接报「社区接口返回异常（HTTP 404）」，积分 / 任务 / 兑换清单全都不显示；但一键里的兑换仍然正常（兑换走的是 `exchange_list` / `exchange`，没动）。

**根因**：服务端把签到相关接口整体换了一代，旧接口从路由里摘掉，返回的是网关的纯文本 `404 page not found`（不是业务 JSON），所以被当成「接口返回异常」：

| 旧接口（已 404） | 新接口 |
| --- | --- |
| `GET /community/task/get_current_sign_in_status` | `POST /community/task/sign_in_record`，看 `normal.today_signed` |
| `POST /community/task/sign_in` | `POST /community/task/common_sign_in` |
| `GET /community/task/get_month_sign_in_status` | 同 `sign_in_record` |

**新契约实测（2026-12-02 17:20，国服 uid 304467）**：

1. `sign_in_record` → `normal.today_signed: false`、`signed_count: 0`、`total_days: 31`、`score: 530`
2. `common_sign_in` → `data.normal_success: true`，直接回整份签到记录：`today_signed: true`、`signed_count: 1`、**日历第 2 格**变 `is_signed: true`
3. `sign_in_record` → `today_signed: true`、`score: 570`（签到 +40 积分；道具按当月日历当天那格发，这次是「解析图纸 ×2000」）

**实现要点（两端一致）**：

- 状态只认 `sign_in_record.normal.today_signed`；签到动作打 `common_sign_in`；`30010` 仍当「今日已签到」标 `skip`。
- **`common_sign_in` 不返回奖励字段**（官方前端也是签完重拉记录），所以签到成功文案 = 签到前后 `sign_in_record` 的日历 diff（哪一天从「未签」变「已签」就是这次拿到的道具）+ `score` 差值。
- 不要用 `normal.next_sign_reward` 当「今天会拿到的奖励」：它按「累计签到数 + 1」给，漏签时对不上（12-02 实测它报的是第 1 格战场报告，实际发的是第 2 格解析图纸）。
- PC 的 `snapshot()` 改成**分区容错**：某个接口挂了只让那块留空并写进 `error` 字段，不再让整页 404；只有 401（令牌失效）继续上抛，触发「重新绑定」提示。

## 8. 未验证与风险

- 服务端是否校验 `Origin`/`Referer` 未单独验证（抓包里都带了；CORS 全开通常不校验）。
- `30011` 不区分「积分不足 / 次数用尽 / 商品下架」，实现时必须在本地预判并给出准确提示。
- 社区 JWT 过期后的续期完全依赖游戏 access_token；只在游戏内登录、没跑过抓包的用户拿不到 access_token。
- 同一账号重复调用 `common_sign_in` 是安全的（`30010`）；兑换必须先查列表，避免重复消耗积分。

## 9. 2026-12-15 新增每日任务「发布一个评论或者帖子」

**任务列表变化（2026-12-15 23:59 实测，uid 304467）**：`daily_task` 新增
`发布一个评论或者帖子`（`单次+15经验，完成1次后+40积分`，`max_complete_count: 1`），
并新增 `每日签到`；其余浏览/点赞/分享与 `more_task` 不变。**不需要发主帖**，评论即可计数。

**接口（官方前端 bundle 逆向 + 2026-12-16 00:02 实测）**：

```
POST /community/comment/reply        Authorization: <社区 JWT>
{"topic_id":228,"content":"<p><img class=\"emoji\" src=\"https://community-cdn.exiliumgf.com/prod/emoji/开心.png\" alt=\"\" data-href=\"\"></p>","comment_id":0,"comment_sub_id":0,"code":""}
-> {"Code":0,"Message":"发布成功","data":{}}
```

- `topic_id=228` 是官方「《少女前线2：追放》集中水楼贴」（美玲，2024-06-03 起，2000+ 评论），
  适合每天发一条水评论。
- 顶级评论 `comment_id=0`、`comment_sub_id=0`；`code` 官方前端固定带空串（收到
  `1008`/`20027` 会弹图形验证码，需要在社区页面手动过一次）。
- **表情必须是 HTML `<img class="emoji">` 标签，不能发裸链接或转义文本**：
  前端评论内容用 `innerHTML` 渲染，裸 URL / `&lt;img&gt;` 只会显示成文字。
  `开心.png` 必须与 `GET /community/emoji` 返回的 `url_path` 完全一致
  （实测 `classify_id=63`、`id=36`、`url_desc=开心`、`https://community-cdn.exiliumgf.com/prod/emoji/开心.png`，
  GET 返回 `image/png` 200）。`<p>` 包裹是官方编辑器形态，服务端会规整成自闭合
  `<img ... alt="" data-href=""/>`。
- **落地复核**：`comment/reply` 的 `data` 为空，成功后重拉
  `GET /community/task/get_current_task_list`，`发布一个评论或者帖子` 的 `complete_count`
  0→1 即完成（实测同时 `score 819→859`（+40）、`exp 19500→19530`、帖子 `comment_num 2174→2175`）。
  幂等判据同样是任务列表：`complete_count >= max_complete_count` 就不要再发评论。
- 查自己刚发的评论：`POST /community/comment/user_own_list` body `{"page_num":1,"page_size":10}`
  返回 `data.list[0]`（含 `comment_id`、`topic_id`、`content`、`create_time`）。
  实测新评论 `comment_id=134112`、`floor_num=2122`，`content` 为
  `<p><img class="emoji" src="https://community-cdn.exiliumgf.com/prod/emoji/开心.png" alt="" data-href=""/></p>`
  （原始 `<img>` 标签，未转义）。
- 查帖子最新评论：`POST /community/comment/list` body `{"topic_id":228,"sort":2}`
  （`sort=1` 最早、`sort=2` 最新）；不要同时传 `last_id:0,only_author:0,hot_value:0`，
  实测服务端会回 `Code=10000 invalid param`。
- 实现（两端一致）：`complete_daily_tasks` 按任务名含「评论」/「发帖」判断缺口，
  `>0` 才发一条评论到 228；失败（含验证码/20005）记入 `skipped` 不中断其他步骤，
  最终仍以任务列表 before/after 的 `发布一个评论或者帖子` 进度判定是否完成。
