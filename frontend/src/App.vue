<template>
  <div class="app-shell">
    <!-- 自绘窗口标题栏 -->
    <header class="window-titlebar">
      <div class="window-titlebar-drag pywebview-drag-region">
        <img class="window-titlebar-logo" :src="appIconUrl" alt="" aria-hidden="true">
        <span class="window-titlebar-title">夏克里助手</span>
      </div>
      <div class="window-controls" aria-label="窗口控制">
        <button type="button" class="window-control" aria-label="最小化" title="最小化" @click="windowControl('window_minimize')">
          <AppIcon name="window-minimize" :size="13" />
        </button>
        <button type="button" class="window-control" :aria-label="windowMaximized ? '还原' : '最大化'" :title="windowMaximized ? '还原' : '最大化'" @click="windowControl('window_toggle_maximize')">
          <AppIcon :name="windowMaximized ? 'window-restore' : 'window-maximize'" :size="12" />
        </button>
        <button type="button" class="window-control window-control--close" aria-label="关闭" title="关闭" @click="windowControl('window_close')">
          <AppIcon name="close" :size="14" />
        </button>
      </div>
    </header>

    <!-- 全屏加载遮罩 -->
    <div v-if="isLoading" class="loading-overlay">
      <div class="loading-content">
        <span class="app-spinner spinner-big" />
        <span class="loading-text">正在加载角色数据...</span>
      </div>
    </div>

    <!-- 侧边导航 -->
    <aside class="sidebar">
      <nav class="side-nav">
        <button type="button" class="nav-item" :class="{ active: view === 'overview' }" @click="view = 'overview'">
          <AppIcon name="grid" :size="16" />
          <span class="nav-copy"><strong>抽卡分析</strong></span>
        </button>
        <button type="button" class="nav-item" :class="{ active: view === 'tools' }" @click="switchToTools">
          <AppIcon name="tool" :size="16" />
          <span class="nav-copy"><strong>工具</strong></span>
        </button>
        <button type="button" class="nav-item" :class="{ active: view === 'community' }" @click="switchToCommunity">
          <AppIcon name="gift" :size="16" />
          <span class="nav-copy"><strong>社区</strong></span>
        </button>
      </nav>
      <div class="side-footer">
        <div class="side-status">
          <span class="app-dot" :class="statusDotClass" />
          <span>{{ statusShort }}</span>
        </div>
        <div class="side-meta"><span>v{{ currentVersion }}</span></div>
      </div>
    </aside>

    <!-- 主列：顶栏 + 内容 -->
    <div class="main-col">
      <header class="topbar">
        <div class="topbar-left">
          <div class="record-field">
            <span class="record-label">账号</span>
            <AppSelect
              v-model="selectedRecordId"
              :options="recordList"
              placeholder="选择抽卡记录"
              @change="onRecordChange"
            />
          </div>
        </div>
        <div class="topbar-right">
          <AppButton v-if="certInstalled === false" variant="warning" :loading="installingCert" @click="installCert">
            <AppIcon name="shield" :size="14" />
            安装证书
          </AppButton>
          <AppButton variant="primary" :loading="isUpdating" @click="updateRecord">
            <AppIcon name="refresh" :size="14" />
            更新记录
          </AppButton>
          <AppButton variant="quiet" @click="switchToTools">
            <AppIcon name="key" :size="14" />
            导出到小程序
          </AppButton>
          <AppButton variant="quiet" :loading="isSharing" @click="openShareDialog">
            <AppIcon name="share" :size="14" />
            分享
          </AppButton>
          <button
            type="button"
            class="bell-btn"
            :class="{ unread: announcementUnread }"
            aria-label="查看公告"
            @click="openAnnouncement"
          >
            <AppIcon name="bell" :size="16" />
            <span v-if="announcementUnread" class="bell-badge" />
          </button>
        </div>
      </header>

      <main ref="contentRef" class="content" @scroll.passive="onContentScroll">
        <transition name="view-shift" mode="out-in">
          <!-- 总览 -->
          <section v-if="view === 'overview' && !overviewStats.draws" key="empty" class="overview-empty" role="status">
            <AppIcon name="chart" :size="36" />
            <h2>{{ recordList.length && !selectedRecordId ? '请选择抽卡记录' : '暂无抽卡记录' }}</h2>
            <p v-if="recordList.length">在顶部选择账号，或点击「更新记录」获取最新记录。</p>
            <p v-else>点击右上角「更新记录」获取记录，或在「工具」中导入。</p>
          </section>
          <section v-else-if="view === 'overview'" key="overview" class="view-panel">
            <div class="overview-hero">
              <div class="hero-copy">
                <h2 class="page-title">抽卡总览</h2>
              </div>
              <div class="hero-side">
                <div class="quick-stats" aria-label="抽卡数据摘要">
                  <div class="quick-stat"><span>总抽数</span><strong>{{ overviewStats.draws }}</strong></div>
                  <div class="quick-stat" title="四个限定池总抽数 ÷ UP 数"><span>平均 UP</span><strong>{{ overviewStats.averageUp }}</strong></div>
                  <div class="quick-stat" title="仅统计小保底，不含大保底 UP"><span>小保底不歪率</span><strong>{{ overviewStats.notWaiRate }}</strong></div>
                  <div class="quick-stat"><span>五星数</span><strong>{{ overviewStats.ssr }}</strong></div>
                  <div class="quick-stat"><span>活跃卡池</span><strong>{{ overviewStats.activePools }}</strong></div>
                </div>
              </div>
            </div>
            <section v-for="row in poolRows" :key="row.key">
              <div class="section-bar">
                <h3>{{ row.title }}</h3>
                <button type="button" class="row-collapse-btn" :class="{ collapsed: collapsedPoolRows[row.key] }"
                  :aria-expanded="!collapsedPoolRows[row.key]" @click="togglePoolRow(row.key)">
                  {{ collapsedPoolRows[row.key] ? '展开本行' : '收起本行' }}
                  <AppIcon name="chevron-down" :size="11" class="row-collapse-icon" />
                </button>
              </div>
              <div class="pool-grid" :class="{ 'pool-grid--two': row.key === 'custom' }">
                <article v-for="pool in row.pools" :key="pool.key" class="pool-card">
                  <h4 class="pool-name">{{ pool.label }}</h4>
                  <GachaItem :pool_type="pool.key" :collapsed="collapsedPoolRows[row.key]">
                    <template #summary>
                      <PoolAnalytics v-if="pool.total" :pool="pool" :compact="collapsedPoolRows[row.key]" />
                    </template>
                  </GachaItem>
                </article>
              </div>
            </section>
          </section>
          <!-- 工具 -->
          <section v-else-if="view === 'tools'" key="tools" class="tools-view view-panel">
            <div class="tools-intro">
              <div>
                <h2 class="page-title">工具与状态</h2>
              </div>
              <div class="system-ready">
                <span class="app-dot" :class="statusDotClass" />
                <div><strong>{{ statusShort }}</strong></div>
              </div>
            </div>
            <div class="tools-grid">          <div class="tool-card">
            <div class="tool-head">
              <AppIcon name="key" :size="16" class="tool-icon" />
              <h3>小程序导入钥匙</h3>
            </div>
            <p class="tool-desc">
              在「夏克里助手」小程序的「抽卡分析」页粘贴钥匙。钥匙含登录凭证，请勿分享或保存。
            </p>
            <div class="key-grid">
              <div class="key-field">
                <span class="key-label">捕获状态</span>
                <span class="key-value">{{ keyCaptureText }}</span>
              </div>
              <div class="key-field">
                <span class="key-label">游戏渠道</span>
                <span class="key-value">{{ keyStatus?.channel_label || '—' }}</span>
              </div>
              <div class="key-field">
                <span class="key-label">凭证有效期</span>
                <span class="key-value" :class="{ expired: keyStatus?.expired }">{{ keyStatus?.remaining_text || '未知' }}</span>
              </div>
            </div>
            <div v-if="keyStatus?.needs_manual_uid && keyReady" class="key-uid-row">
              <label class="key-label" for="key-uid-input">B服钥匙需要补填游戏 UID（游戏内个人信息页可见）</label>
              <input
                id="key-uid-input"
                v-model="keyUidInput"
                class="app-input"
                placeholder="游戏 UID（4-32 位数字）"
                inputmode="numeric"
                maxlength="32"
              />
            </div>
            <div class="tool-actions">
              <AppButton size="sm" variant="ghost" :loading="keyStatusLoading" @click="refreshKeyStatus">
                <AppIcon name="refresh" :size="13" />
                刷新状态
              </AppButton>
              <AppButton size="sm" variant="primary" :loading="keyVerifying" :disabled="!keyReady" @click="startExportKey">
                生成导出钥匙
              </AppButton>
            </div>
          </div>

          <!-- 运行状态 -->
          <div class="tool-card">
            <div class="tool-head">
              <span class="app-dot" :class="statusDotClass" />
              <h3>运行状态</h3>
            </div>
            <div class="status-rows">
              <div class="status-row">
                <span class="status-label">代理</span>
                <span class="status-value">{{ proxyStatusText }}</span>
              </div>
              <div class="status-row">
                <span class="status-label">捕获</span>
                <span class="status-value">{{ captureText }}</span>
              </div>
              <div class="status-row">
                <span class="status-label">日志文件</span>
                <span class="status-value status-path">{{ logPath || '（尚未生成）' }}</span>
              </div>
              <div class="status-hint">{{ statusHint }}</div>
            </div>
            <div class="tool-actions">
              <AppButton size="sm" variant="quiet" @click="openLogFile">
                <AppIcon name="external" :size="13" />
                打开日志文件
              </AppButton>
            </div>
          </div>

          <!-- 记录互导 -->
          <div class="tool-card">
            <div class="tool-head">
              <AppIcon name="grid" :size="16" class="tool-icon" />
              <h3>记录导入 / 导出</h3>
            </div>
            <p class="tool-desc">
              导入时先备份，再合并本地记录。文件缺少 UID 时，请选择或填写账号。
            </p>
            <div class="tool-actions">
              <AppButton size="sm" variant="quiet" @click="importRawJson(false)">导入RawJson</AppButton>
              <AppButton size="sm" variant="quiet" @click="importRawJson(true)">导入RawJson(时间倒序)</AppButton>
              <AppButton size="sm" variant="quiet" @click="importMccExcel">导入MccExcel</AppButton>
              <AppButton size="sm" variant="quiet" @click="importEreJson">导入EreJson</AppButton>
              <AppButton size="sm" variant="quiet" @click="importEreExcel">导入EreExcel</AppButton>
            </div>
            <div class="tool-actions">
              <AppButton size="sm" variant="ghost" @click="exportRawJson">导出RawJson</AppButton>
              <AppButton size="sm" variant="ghost" @click="exportMccExcel">导出MccExcel</AppButton>
            </div>
          </div>

          <!-- 账号管理 -->
          <div class="tool-card">
            <div class="tool-head">
              <AppIcon name="grid" :size="16" class="tool-icon" />
              <h3>账号管理</h3>
            </div>
            <p class="tool-desc">
              删除账号会永久移除该账号的本地记录和备份。
            </p>
            <ul v-if="recordList.length" class="account-rows">
              <li v-for="uid in recordList" :key="uid" class="account-row">
                <span class="account-uid">{{ uid }}</span>
                <span v-if="uid === selectedRecordId" class="account-badge">当前</span>
                <AppButton
                  size="sm"
                  variant="danger"
                  :loading="deletingUid === uid"
                  @click="deleteAccount(uid)"
                >删除</AppButton>
              </li>
            </ul>
            <div v-else class="status-hint">还没有保存任何 UID</div>
          </div>

          <!-- 抓包证书 -->
          <div ref="certCard" class="tool-card cert-card" tabindex="-1" aria-label="抓包证书">
            <div class="tool-head">
              <AppIcon name="shield" :size="16" class="tool-icon" />
              <h3>抓包证书</h3>
            </div>
            <p class="tool-desc">首次获取记录需安装证书以解密抽卡请求。卸载证书会同时解除系统代理。</p>
            <div class="tool-actions">
              <AppButton size="sm" variant="quiet" :loading="installingCert" @click="installCert">安装证书</AppButton>
              <AppButton size="sm" variant="danger" @click="uninstallCert">卸载证书</AppButton>
            </div>
          </div>

          <!-- 版本 -->
          <div class="tool-card">
            <div class="tool-head">
              <h3>版本</h3>
            </div>
            <div class="status-rows">
              <div class="status-row">
                <span class="status-label">当前版本</span>
                <span class="status-value">v{{ currentVersion }}</span>
              </div>
            </div>
            <div class="tool-actions">
              <AppButton size="sm" variant="quiet" @click="checkUpdate">
                <AppIcon name="refresh" :size="13" />
                检查更新
              </AppButton>
              <AppButton size="sm" variant="ghost" @click="openGitHub">
                <AppIcon name="github" :size="13" />
                GitHub 主页
              </AppButton>
            </div>
          </div>
            </div>
          </section>

          <!-- 社区 -->
          <section v-else key="community" class="tools-view view-panel">
            <div class="tools-intro">
              <div>
                <h2 class="page-title">社区日常</h2>
              </div>
              <div class="system-ready">
                <span class="app-dot" :class="communityDotClass" />
                <div><strong>{{ communityStatusText }}</strong></div>
              </div>
            </div>

            <div class="tools-grid community-grid">
              <!-- 账号 / 一键 -->
              <div class="tool-card community-profile">
                <div class="tool-head">
                  <AppIcon name="gift" :size="16" class="tool-icon" />
                  <h3>社区账号</h3>
                </div>
                <div v-if="community?.bound" class="status-rows status-rows--inline">
                  <div class="status-row">
                    <span class="status-label">昵称</span>
                    <span class="status-value">{{ community.nick_name || '—' }}</span>
                  </div>
                  <div class="status-row">
                    <span class="status-label">积分</span>
                    <span class="status-value">{{ community.score ?? '—' }}</span>
                  </div>
                  <div class="status-row">
                    <span class="status-label">等级</span>
                    <span class="status-value">{{ community.level ?? '—' }}（{{ community.exp ?? 0 }} 经验）</span>
                  </div>
                  <div class="status-row">
                    <span class="status-label">令牌有效期</span>
                    <span class="status-value" :class="{ expired: communityTokenExpired }">{{ community.token_exp }}</span>
                  </div>
                  <div class="status-row">
                    <span class="status-label">今日签到</span>
                    <span class="status-value">{{ community.signed_in ? '已签到' : '未签到' }}</span>
                  </div>
                </div>
                <p v-else class="tool-desc">
                  {{ community?.message || '在游戏中打开「招募 · 访问详情」，回到助手更新记录后再绑定。' }}
                </p>
                <p v-if="community?.error" class="tool-desc community-error">状态未完整获取：{{ community.error }}</p>
                <p v-if="communityRunning" role="status" class="tool-desc">{{ communityProgress }}</p>
                <div class="tool-actions">
                  <template v-if="community?.bound">
                    <AppButton size="sm" variant="ghost" :disabled="communityBusy" :loading="communityLoading" @click="refreshCommunity(true)">
                      <AppIcon name="refresh" :size="13" />
                      刷新状态
                    </AppButton>
                    <AppButton
                      size="sm"
                      variant="quiet"
                      :disabled="communityBusy" :loading="communityBinding"
                      title="切换游戏账号后请重新绑定"
                      @click="bindCommunity"
                    >
                      重新绑定
                    </AppButton>
                  </template>
                  <AppButton v-else size="sm" variant="primary" :disabled="communityBusy" :loading="communityBinding" @click="bindCommunity">
                    绑定社区
                  </AppButton>
                  <div class="sign-actions">
                  <label v-if="communityReady" class="shop-auto" title="依次兑换基原信息核、情报拼图 ×20、萨狄斯金、战场报告、解析图纸">
                    <input type="checkbox" :checked="community.auto_exchange" :disabled="communityBusy" @change="toggleAuto">
                    签到时自动兑换
                  </label>
                  <AppButton
                    size="sm"
                    variant="primary"
                    :loading="communityRunning"
                    :disabled="!community?.bound || communityBusy"
                    @click="communityOneClick()"
                  >
                    签到并完成任务
                  </AppButton>
                  </div>
                </div>
              </div>

              <!-- 每日任务 -->
              <div class="tool-card">
                <div class="tool-head">
                  <h3>每日任务</h3>
                </div>
                <div class="status-rows status-rows--split">
                  <div v-for="task in communityTasks" :key="task.task_name" class="status-row">
                    <span class="status-label">{{ task.task_name }}</span>
                    <span class="status-value">{{ task.complete_count }}/{{ task.max_complete_count }}</span>
                  </div>
                  <div v-if="!communityTasks.length" class="status-hint">绑定后显示任务进度</div>
                </div>
              </div>

              <!-- 兑换 -->
              <div class="tool-card is-wide">
                <div class="tool-head">
                  <h3>积分兑换</h3>
                  <strong class="shop-balance">可用积分 {{ community?.score ?? '—' }}</strong>
                </div>
                <div class="shop-grid">
                  <div v-for="item in communityExchange" :key="item.exchange_id" class="shop-slot">
                    <button class="shop-item" :aria-pressed="!!counts[item.exchange_id]"
                      :disabled="communityBusy || !affordable(item)"
                      @click="counts[item.exchange_id] = counts[item.exchange_id] ? 0 : 1">
                      <b>{{ item.item_name }} ×{{ item.item_count }}</b>
                      <strong>◆ {{ item.use_score }} 积分</strong>
                      <small>{{ !remaining(item) ? '已兑完' : affordable(item) ? '剩余 ' + remaining(item) + ' 次' : '积分不足' }}</small>
                    </button>
                    <select v-if="counts[item.exchange_id] && remaining(item) > 1"
                      v-model.number="counts[item.exchange_id]" :disabled="communityBusy"
                      :aria-label="item.item_name + '兑换次数'">
                      <option v-for="n in affordable(item)" :key="n" :value="n">兑换 {{ n }} 次</option>
                    </select>
                  </div>
                  <div v-if="!communityExchange.length" class="status-hint">绑定后显示兑换清单</div>
                </div>
                <div v-if="communityReady" class="shop-footer">
                  <span>已选 {{ chosen.length }} 种 · 兑换后剩余 {{ (community.score ?? 0) - totalCost }} 积分</span>
                  <AppButton class="redeem-primary" variant="primary" :disabled="communityBusy || !chosen.length" @click="manualExchange">
                    兑换所选（{{ totalCost }} 分）
                  </AppButton>
                </div>
              </div>

              <!-- 最近一次执行：执行中也要占位，避免卡片出现/消失导致网格重排 -->
              <div v-if="communityRunning || communitySteps.length" class="tool-card is-wide">
                <div class="tool-head">
                  <h3>最近一次执行</h3>
                </div>
                <div class="status-rows status-rows--inline">
                  <div v-if="communityRunning" class="status-row">
                    <span class="status-label">进行中</span>
                    <span class="status-value">{{ communityProgress }}</span>
                  </div>
                  <div v-for="(step, index) in communitySteps" :key="index" class="status-row">
                    <span class="status-label">{{ step.name }}</span>
                    <span class="status-value" :class="{ expired: step.status === 'error' }">{{ step.message }}</span>
                  </div>
                </div>
              </div>
            </div>
          </section>
        </transition>
        <transition name="backtop">
          <button v-if="showBackToTop && view === 'overview'" type="button" class="back-to-top" aria-label="回到顶部" title="回到顶部" @click="scrollOverviewToTop">
            <AppIcon name="chevron-down" :size="14" />
            <span>TOP</span>
          </button>
        </transition>
      </main>
    </div>

    <!-- 离屏截图容器（用于生成分享图片，保持浅色样式） -->
    <div ref="screenshotContainerRef" class="screenshot-container">
      <div class="screenshot-pools-row">
        <section v-for="pool in shareAnalyticsPools" :key="pool.key" class="screenshot-pool-item">
          <h3 class="screenshot-pool-title">{{ pool.label }}</h3>
          <GachaItem :pool_type="pool.key" share-mode>
            <template #before-bars>
              <PoolAnalytics :pool="pool" compact />
            </template>
          </GachaItem>
        </section>
      </div>
    </div>

    <AppDialog v-model="shareDialogVisible" title="选择分享卡池" width="420px">
      <div class="share-pool-list">
        <AppCheck
          v-for="pool in sharePoolOptions"
          :key="pool.key"
          :model-value="selectedSharePools.includes(pool.key)"
          :disabled="!sharePoolHasRecords(pool.storeKey)"
          @change="(val) => toggleSharePool(pool.key, val)"
        >
          <span class="share-pool-name">{{ pool.label }}</span>
          <span v-if="!sharePoolHasRecords(pool.storeKey)" class="share-pool-empty">（无记录）</span>
        </AppCheck>
      </div>
      <template #footer>
        <AppButton variant="quiet" @click="shareDialogVisible = false">取消</AppButton>
        <AppButton
          variant="primary"
          :disabled="selectedSharePools.length === 0"
          :loading="isSharing"
          @click="confirmShare"
        >生成分享图</AppButton>
      </template>
    </AppDialog>

    <!-- 上次更新未完成：查看日志 / 一键回滚 / 继续使用 -->
    <AppDialog
      v-model="updateNoticeVisible"
      :title="updateNotice.rolled_back ? '更新失败，已自动回滚' : '上次更新未完成'"
      width="540px"
      :close-on-click-outside="false"
    >
      <div class="update-notice">
        <p class="update-notice-text">{{ updateNoticeText }}</p>
        <p v-if="updateNotice.error" class="update-notice-error">原因：{{ updateNotice.error }}</p>
        <p class="update-notice-tip">更新日志：{{ updateNotice.updater_log }}</p>
      </div>
      <template #footer>
        <AppButton variant="quiet" @click="openUpdateLog">查看更新日志</AppButton>
        <AppButton v-if="updateNotice.can_rollback" variant="danger" @click="rollbackUpdate">回滚到上一版本</AppButton>
        <AppButton variant="primary" @click="dismissUpdateNotice">继续使用</AppButton>
      </template>
    </AppDialog>

    <!-- 公告：文字 + 图片，首次出现新公告时自动打开 -->
    <AppDialog v-model="announcementDialogVisible" width="680px" :show-close="false" :close-on-click-outside="false">
      <template #header>
        <div class="announcement-header">
          <div class="announcement-kicker"><span class="announcement-kicker-line"></span>公告</div>
          <button type="button" class="announcement-close" aria-label="关闭公告" @click="announcementDialogVisible = false">
            <AppIcon name="close" :size="16" />
          </button>
          <div class="announcement-title">{{ announcement?.title || '公告' }}</div>
          <div v-if="announcementDate" class="announcement-meta">{{ announcementDate }}</div>
        </div>
      </template>
      <div class="announcement-content">
        <div v-if="announcement?.body" class="announcement-copy">{{ announcement.body }}</div>
        <div v-if="announcementImages.length" class="announcement-images">
          <img
            v-for="(image, index) in announcementImages"
            :key="`${image}-${index}`"
            class="announcement-image"
            :src="image"
            alt="公告图片"
            loading="lazy"
            @click="openLightbox(index)"
          />
        </div>
      </div>
      <template #footer>
        <AppButton variant="primary" @click="announcementDialogVisible = false">知道了</AppButton>
      </template>
    </AppDialog>

    <!-- 钥匙已核验：确认后复制（复制动作不再发网络请求） -->
    <AppDialog v-model="keyDialogVisible" title="钥匙已核验" width="460px" :close-on-click-outside="false">
      <div class="key-confirm-rows">
        <div class="status-row">
          <span class="status-label">UID</span>
          <span class="status-value">{{ keyVerified?.uid }}</span>
        </div>
        <div class="status-row">
          <span class="status-label">渠道</span>
          <span class="status-value">{{ keyVerified?.channel_label }}</span>
        </div>
        <div class="status-row">
          <span class="status-label">有效期</span>
          <span class="status-value" :class="{ expired: keyVerified?.expired }">{{ keyVerified?.remaining_text || '未知' }}</span>
        </div>
      </div>
      <p class="key-confirm-tip">
        点「复制到剪贴板」后，打开微信小程序「夏克里助手」→ 抽卡分析 → 粘贴钥匙即可导入。
        钥匙是短期凭证，导入完成后不要保存或发给他人。
      </p>
      <template #footer>
        <AppButton variant="quiet" @click="keyDialogVisible = false">取消</AppButton>
        <AppButton variant="primary" :loading="copyingKey" @click="copyKey">复制到剪贴板</AppButton>
      </template>
    </AppDialog>

    <AppLightbox v-model="lightboxVisible" v-model:index="lightboxIndex" :images="announcementImages" />
    <ImportTargetDialog
      v-model="importTargetVisible"
      :uids="importTargetUids"
      @confirm="onImportTargetPick"
      @cancel="onImportTargetCancel"
    />
    <AppToastHost />
    <AppConfirmHost />
  </div>
</template>

<script setup>
  import {ref, computed, watch, onMounted, onUnmounted, nextTick} from 'vue'
  import GachaItem from './components/GachaItem.vue'
  import PoolAnalytics from './components/PoolAnalytics.vue'
  import html2canvas from 'html2canvas'
  import {useGachaRecordStore} from '@/stores/gachaRecord'
  import {useSSRStore} from '@/stores/ssr'
  import {useImageCacheStore} from '@/stores/imageCache'
  import versionInfo from '@/../../version.json'
  import {waitForApi, withTimeout} from './utils/bridge'
  const appIconUrl = import.meta.env.BASE_URL + 'favicon.ico'

  import AppButton from './ui/AppButton.vue'
  import AppCheck from './ui/AppCheck.vue'
  import AppDialog from './ui/AppDialog.vue'
  import AppIcon from './ui/AppIcon.vue'
  import AppLightbox from './ui/AppLightbox.vue'
  import AppSelect from './ui/AppSelect.vue'
  import AppToastHost from './ui/AppToastHost.vue'
  import AppConfirmHost from './ui/AppConfirmHost.vue'
  import ImportTargetDialog from './components/ImportTargetDialog.vue'
  import {toast} from './ui/toast'
  import {confirmDialog} from './ui/confirm'

  const gachaRecordStore = useGachaRecordStore()
  const ssrStore = useSSRStore()
  const imageCacheStore = useImageCacheStore()

  const recordList = ref([])
  const selectedRecordId = ref('')
  const currentVersion = ref(versionInfo.current_version)
  const announcement = ref(null)
  const announcementDialogVisible = ref(false)
  const announcementUnread = ref(false)
  const announcementLoading = ref(false)
  const announcementImages = computed(() => {
    const images = announcement.value?.images
    return Array.isArray(images) ? images : []
  })
  const announcementDate = computed(() => {
    const timestamp = Number(announcement.value?.published_at || 0)
    if (!Number.isFinite(timestamp) || timestamp <= 0) return ''
    try {
      return new Intl.DateTimeFormat('zh-CN', {
        year: 'numeric', month: '2-digit', day: '2-digit',
        hour: '2-digit', minute: '2-digit', hour12: false,
      }).format(new Date(timestamp * 1000))
    } catch (e) {
      return ''
    }
  })
  const isUpdating = ref(false)
  const isLoading = ref(true)
  const isSharing = ref(false)
  const screenshotContainerRef = ref(null)
  const windowMaximized = ref(false)
  const contentRef = ref(null)
  const showBackToTop = ref(false)
  const collapsedPoolRows = ref({ main: false, custom: false })

  // 总览摘要：按卡池去重统计展示，不改变 GachaItem 的保底计算口径
  const overviewStats = computed(() => {
    let draws = 0, ssr = 0, activePools = 0
    let limitedDraws = 0, ups = 0, attempts = 0, misses = 0
    for (const pool of analyticsPools.value) {
      draws += pool.total
      ssr += pool.rarity[5]
      if (pool.total) activePools++
      if (pool.isPermanent) continue
      // 各池独立判定大小保底，再合计次数，不能平均各池百分比。
      limitedDraws += pool.total
      ups += pool.upCount
      attempts += pool.smallPityCount
      misses += pool.waiCount
    }
    return {
      draws, ssr, activePools,
      averageUp: ups ? `${Math.round(limitedDraws / ups)} 抽` : '—',
      notWaiRate: attempts ? `${((attempts - misses) * 100 / attempts).toFixed(1)}%` : '—',
    }
  })

  const analyticsPools = computed(() => {
    const permanent = ssrStore.SSR_permanent || {}
    const permanentSet = new Set(Object.keys(permanent).map(String))
    const srMap = { ...(ssrStore.SR_character || {}), ...(ssrStore.SR_weapon || {}) }
    const definitions = [
      { key: 'character', code: 'POOL / 01', label: '角色池', type: 'CHARACTER', records: gachaRecordStore.characterGacha, ssrMap: { ...permanent, ...(ssrStore.SSR_character || {}) }, isPermanent: false },
      { key: 'weapon', code: 'POOL / 02', label: '武器池', type: 'WEAPON', records: gachaRecordStore.weaponGacha, ssrMap: { ...permanent, ...(ssrStore.SSR_weapon || {}) }, isPermanent: false },
      { key: 'permanent', code: 'POOL / 03', label: '常驻池', type: 'STANDARD', records: gachaRecordStore.permanentGacha, ssrMap: permanent, isPermanent: true },
      { key: 'custom_character', code: 'POOL / C1', label: '自选角色池', type: 'TARGET', records: gachaRecordStore.customCharacterGacha, ssrMap: { ...permanent, ...(ssrStore.SSR_custom_character || {}) }, isPermanent: false },
      { key: 'custom_weapon', code: 'POOL / C2', label: '自选武器池', type: 'TARGET', records: gachaRecordStore.customWeaponGacha, ssrMap: { ...permanent, ...(ssrStore.SSR_custom_weapon || {}) }, isPermanent: false },
    ]

    return definitions.map((definition) => {
      const pages = Array.isArray(definition.records) ? definition.records : []
      const draws = pages.flatMap((page, pageIndex) =>
        (page?.data?.list || []).map((draw) => ({ ...draw, pageIndex }))
      ).sort((a, b) => {
        if (b.time !== a.time) return b.time - a.time
        return a.pageIndex - b.pageIndex
      }).map((draw, drawIndex) => ({ ...draw, drawIndex }))

      const rarity = { 5: 0, 4: 0, 3: 0 }
      for (const draw of draws) {
        const item = String(draw.item)
        if (Object.prototype.hasOwnProperty.call(definition.ssrMap, item)) rarity[5]++
        else if (Object.prototype.hasOwnProperty.call(srMap, item)) rarity[4]++
        else rarity[3]++
      }

      const ssrDraws = draws
        .filter((draw) => Object.prototype.hasOwnProperty.call(definition.ssrMap, String(draw.item)))
        .map((draw) => ({
          item: String(draw.item),
          name: definition.ssrMap[String(draw.item)],
          time: draw.time,
          drawIndex: draw.drawIndex,
          isWai: !definition.isPermanent && permanentSet.has(String(draw.item)),
        }))

      const fiveStars = ssrDraws.map((item, index) => {
        const next = ssrDraws[index + 1]
        const costDraws = next ? next.drawIndex - item.drawIndex : draws.length - item.drawIndex
        return { ...item, costDraws }
      })
      const upCount = fiveStars.filter((item) => !item.isWai).length
      const waiCount = fiveStars.filter((item) => item.isWai).length
      // 歪率按「小保底」口径：分母只算未处于大保底时抽出的五星。
      // 歪后下一金必为 UP，那颗大保底金不是一次 50/50，不能进分母；
      // 否则「歪 + 大保底 UP」会被算成 1/2 = 50%，实际小保底歪率是 1/1 = 100%。
      // fiveStars 是「新→旧」且 drawIndex=0 是最新一抽，所以按 drawIndex 降序才是旧→新。
      const chronologicalStars = [...fiveStars].sort((a, b) => b.drawIndex - a.drawIndex)
      let smallPityCount = 0
      let guaranteed = false
      for (const star of chronologicalStars) {
        if (star.isWai) {
          smallPityCount += 1
          guaranteed = true
        } else if (guaranteed) {
          guaranteed = false
        } else {
          smallPityCount += 1
        }
      }
      const expectedPulls = (hits) => hits > 0 ? (draws.length / hits).toFixed(1) : '—'

      return {
        ...definition,
        total: draws.length,
        pad: fiveStars.length ? fiveStars[0].drawIndex : draws.length,
        rarity,
        fiveStars,
        upCount, waiCount, smallPityCount,
        avgSSR: expectedPulls(rarity[5]),
        avgUp: definition.isPermanent ? '—' : expectedPulls(upCount),
        waiRate: definition.isPermanent ? '—' : (smallPityCount ? ((waiCount / smallPityCount) * 100).toFixed(1) : '0.0'),
      }
    })
  })
  // ---------------- 视图与卡池行收缩 ----------------
  const view = ref('overview')
  const onContentScroll = () => {
    showBackToTop.value = (contentRef.value?.scrollTop || 0) > 360
  }
  const scrollOverviewToTop = () => {
    contentRef.value?.scrollTo({ top: 0, behavior: 'smooth' })
  }
  const poolRows = computed(() => [
    { key: 'main', title: '卡池记录', pools: analyticsPools.value.filter(pool => !pool.key.startsWith('custom_')) },
    { key: 'custom', title: '自选采购记录', pools: analyticsPools.value.filter(pool => pool.key.startsWith('custom_')) },
  ])
  const togglePoolRow = (row) => {
    collapsedPoolRows.value[row] = !collapsedPoolRows.value[row]
  }

  // 自绘标题栏控制；浏览器预览时接口不存在则静默跳过
  const windowControl = async (method) => {
    const api = window.pywebview?.api
    if (!api || typeof api[method] !== 'function') return
    try {
      const result = await api[method]()
      if (method === 'window_toggle_maximize' && result?.status === 'success') {
        windowMaximized.value = !!result.maximized
      }
    } catch (e) {
      toast.error(`窗口操作失败: ${e.message || e}`)
    }
  }
  const switchToTools = () => {
    view.value = 'tools'
    // 状态面板的信息要新；钥匙状态是纯本地解码，顺手刷一次也不贵
    refreshStatus(false)
    if (!keyStatus.value) refreshKeyStatus()
  }

  // ---------------- 社区（签到 / 每日任务 / 兑换） ----------------
  // 令牌与请求细节都在 backend/community.py；这里只负责展示与按钮反馈。
  const community = ref(null)
  const communityLoading = ref(false)
  const communityBinding = ref(false)
  const communityRunning = ref(false)
  const communityProgress = ref("")
  const communitySteps = ref([])
  const communityReady = computed(() => !!community.value?.bound)
  const communityTasks = computed(() => [
    ...(community.value?.tasks?.daily || []),
    ...(community.value?.tasks?.more || []),
  ])
  const communityExchange = computed(() => (community.value?.exchange || []).map(item =>
    Number(item.exchange_id) === 1 ? {
      ...item, item_count: item.item_count * 2, use_score: item.use_score * 2,
      max_exchange_count: item.max_exchange_count - item.exchange_count >= 2 ? 1 : 0,
      exchange_count: 0,
    } : item
  ))
  const communityTokenExpired = computed(
    () => !!community.value?.token_exp_ts && community.value.token_exp_ts * 1000 < Date.now(),
  )
  const communityDotClass = computed(() => {
    if (!communityReady.value) return 'bad'
    return community.value?.signed_in ? 'ok' : 'warn'
  })
  const communityStatusText = computed(() => {
    if (communityLoading.value) return '读取中'
    if (!community.value) return '未连接'
    if (!communityReady.value) return '未绑定'
    return communityTokenExpired.value ? '登录已过期，请重新绑定' : '已连接'
  })

  const refreshCommunity = async (notify = false) => {
    const api = window.pywebview?.api
    if (!api || typeof api.get_community_status !== 'function') return
    communityLoading.value = true
    try {
      const res = await withTimeout(api.get_community_status(), 20000)
      if (res?.status === 'success') {
        community.value = res.data || {}
        if (notify) toast.success('社区状态已刷新')
      } else {
        toast.error(res?.msg || '读取社区状态失败')
      }
    } catch (e) {
      toast.error(`读取社区状态失败: ${e.message || e}`)
    } finally {
      communityLoading.value = false
    }
  }

  const switchToCommunity = () => {
    view.value = 'community'
    if (!community.value && !communityLoading.value) refreshCommunity(false)
  }

  const bindCommunity = async () => {
    const api = window.pywebview?.api
    if (!api || typeof api.bind_community !== 'function') return
    communityBinding.value = true
    try {
      const res = await withTimeout(api.bind_community(), 30000)
      if (res?.status === 'success') {
        community.value = res.data || {}
        toast.success(`已绑定社区账号${community.value?.nick_name ? '：' + community.value.nick_name : ''}`)
      } else {
        toast.error(res?.msg || '绑定社区失败')
      }
    } catch (e) {
      toast.error(`绑定社区失败: ${e.message || e}`)
    } finally {
      communityBinding.value = false
    }
  }

  const counts = ref({})
  const savingAuto = ref(false)
  const communityBusy = computed(() => savingAuto.value || communityRunning.value || communityLoading.value || communityBinding.value)
  const remaining = item => Math.max(0, item.max_exchange_count - item.exchange_count)
  const affordable = item => {
    const current = counts.value[item.exchange_id] || 0
    const budget = (community.value?.score ?? 0) - totalCost.value
    return item.use_score > 0 ? Math.min(remaining(item), current + Math.floor(budget / item.use_score)) : remaining(item)
  }
  const chosen = computed(() => communityExchange.value.filter(item => counts.value[item.exchange_id]))
  const totalCost = computed(() => chosen.value.reduce((sum, item) => sum + counts.value[item.exchange_id] * item.use_score, 0))
  watch(community, () => { counts.value = {} })
  async function toggleAuto(event) {
    savingAuto.value = true
    try {
      community.value.auto_exchange = await window.pywebview.api.set_community_auto(event.target.checked)
    } catch {
      event.target.checked = community.value.auto_exchange
      toast.error('自动兑换设置保存失败')
    } finally {
      savingAuto.value = false
    }
  }
  async function manualExchange() {
    const cost = totalCost.value
    if (cost > community.value.score) return toast.warning('积分不足')
    const plan = Object.fromEntries(chosen.value.map(i => [i.exchange_id, counts.value[i.exchange_id]]))
    const message = chosen.value.map(i => i.item_name + ' ×' + i.item_count + '，兑换 ' + plan[i.exchange_id] + ' 次').join('\n')
    if (await confirmDialog({title: '确认消耗 ' + cost + ' 积分？', message, confirmText: '兑换', cancelText: '取消'})) {
      if (plan[1]) plan[1] *= 2
      await communityOneClick(plan, cost)
    }
  }
  const communityOneClick = async (plan = null, cost = 0) => {
    const api = window.pywebview?.api
    if (!api || typeof api.community_one_click !== 'function') return
    if (communityRunning.value) return
    communityRunning.value = true
    communityProgress.value = plan ? '准备兑换…' : '准备签到…'
    let active = true
    let timer
    async function pollProgress() {
      try {
        const stage = await api.community_progress()
        if (active && stage) communityProgress.value = stage + '…'
      } catch {
        // 进度读取失败不影响本轮执行。
      }
      if (active) timer = setTimeout(pollProgress, 350)
    }
    timer = setTimeout(pollProgress, 250)
    communitySteps.value = []
    try {
      const res = await withTimeout(api.community_one_click(plan, cost, !!community.value.auto_exchange), 120000)
      if (res?.status === 'success') {
        const data = res.data || {}
        communitySteps.value = data.steps || []
        if (data.account) community.value = data.account
        const failed = communitySteps.value.some((step) => step.status === 'error')
        if (failed) toast.warning('部分步骤失败，请看「最近一次执行」')
        else toast.success(plan ? '兑换已完成' : '社区日常已完成')
      } else {
        toast.error(res?.msg || '一键执行失败')
      }
    } catch (e) {
      toast.error(`一键执行失败: ${e.message || e}`)
    } finally {
      active = false
      clearTimeout(timer)
      communityRunning.value = false
    }
  }

  // ---------------- 分享：选择要分享的卡池 ----------------
  // 顺序与主界面一致；勾选只影响出图，不影响主界面显示（和「自选采购」开关互不干扰）
  const sharePoolOptions = [
    { key: 'character', label: '角色池', storeKey: 'character_pool' },
    { key: 'weapon', label: '武器池', storeKey: 'weapon_pool' },
    { key: 'permanent', label: '常驻池', storeKey: 'permanent_pool' },
    { key: 'custom_character', label: '自选角色池', storeKey: 'custom_character_pool' },
    { key: 'custom_weapon', label: '自选武器池', storeKey: 'custom_weapon_pool' },
  ]
  const shareDialogVisible = ref(false)
  const selectedSharePools = ref([])
  const shareAnalyticsPools = computed(() =>
    analyticsPools.value.filter((pool) => selectedSharePools.value.includes(pool.key))
  )
  const sharePoolHasRecords = (storeKey) => {
    const pages = (gachaRecordStore.gacha || {})[storeKey] || []
    return Array.isArray(pages) && pages.some((page) => ((page || {}).data || {}).list?.length > 0)
  }


  const toggleSharePool = (key, checked) => {
    if (checked) {
      if (!selectedSharePools.value.includes(key)) selectedSharePools.value.push(key)
    } else {
      selectedSharePools.value = selectedSharePools.value.filter((item) => item !== key)
    }
    // 保持固定顺序（角色/武器/常驻/自选角色/自选武器）
    const order = sharePoolOptions.map((pool) => pool.key)
    selectedSharePools.value.sort((a, b) => order.indexOf(a) - order.indexOf(b))
  }

  // 点「分享」：先弹选择框，默认只勾有记录的池子；没有任何记录时直接提示
  const openShareDialog = () => {
    const withRecords = sharePoolOptions.filter((pool) => sharePoolHasRecords(pool.storeKey))
    if (withRecords.length === 0) {
      toast.warning('还没有抽卡记录，先点「更新记录」或导入一份记录吧')
      return
    }
    selectedSharePools.value = withRecords.map((pool) => pool.key)
    shareDialogVisible.value = true
  }

  const confirmShare = async () => {
    if (selectedSharePools.value.length === 0) return
    shareDialogVisible.value = false
    await shareScreenshot()
  }

  // 将 html2canvas 暴露到全局，供后端 evaluate_js 调用
  window.html2canvas = html2canvas

  // 角色/武器图片走 24 小时磁盘缓存，避免每次重启都重新拉取
  const isWeaponImage = (itemId) => {
    const key = String(itemId)
    const weaponMaps = [ssrStore.SSR_weapon, ssrStore.SSR_custom_weapon]
    const characterMaps = [ssrStore.SSR_character, ssrStore.SSR_custom_character]
    if (weaponMaps.some((map) => map && Object.prototype.hasOwnProperty.call(map, key))) return true
    if (characterMaps.some((map) => map && Object.prototype.hasOwnProperty.call(map, key))) return false
    return key.length === 5
  }
  const collectGachaImageUrls = (gacha = gachaRecordStore.gacha) => {
    const draws = Object.values(gacha || {}).flatMap((pages) =>
      (Array.isArray(pages) ? pages : []).flatMap((page) => page?.data?.list || [])
    )
    const urls = draws.map((draw) => {
      const item = String(draw.item)
      return `https://static.gf2gacha-xkl.uk/images/${isWeaponImage(item) ? 'weapon' : 'character'}/${item}.png`
    })
    return [...new Set(urls)]
  }
  const preloadGachaImages = async (gacha = gachaRecordStore.gacha) => {
    const urls = collectGachaImageUrls(gacha)
    if (urls.length) await imageCacheStore.ensureImages(urls)
  }
  // ---------------- 分享图标预热 ----------------
  // 分享慢的根源是要把每张五星图标下载成 base64（图床没有 CORS 头，画进 canvas
  // 会被跨域污染，所以只能由 Python 下载）。这里在数据一到位时就把图标交给后端
  // 后台缓存，用户点「分享」时基本就是纯本地操作了。
  let prefetchTimer = null
  const prefetchShareIcons = () => {
    clearTimeout(prefetchTimer)
    prefetchTimer = setTimeout(async () => {
      if (!(await waitForApi())) return
      try {
        await nextTick()
        const urls = Array.from(document.querySelectorAll('.screenshot-container img'))
          .map((img) => img.getAttribute('src'))
          .filter((src) => src && src.startsWith('http'))
        if (!urls.length) return
        const res = await window.pywebview.api.prefetch_share_images(urls)
        console.log('[分享] 图标预热:', res && res.msg)
      } catch (e) {
        console.error('[分享] 图标预热失败:', e)
      }
    }, 1200)
  }
  watch(() => gachaRecordStore.gacha, () => {
    preloadGachaImages()
    prefetchShareIcons()
  })

  // ---------------- 代理 / 捕获状态 ----------------
  // 「更新记录」只是重放上一次抓到的游戏请求，所以界面上必须能看出来
  // 代理有没有起来、有没有抓到过请求，否则用户只会看到一句没头没尾的失败。
  const proxyReady = ref(false)
  const proxyApplied = ref(false)
  const proxyError = ref('')
  const proxyPort = ref(null)
  const captureInfo = ref({})
  const lastSeenCapture = ref('')
  const logPath = ref('')
  let statusTimer = null

  const captureReplayable = computed(() => !!captureInfo.value.replayable)

  const captureText = computed(() => {
    const info = captureInfo.value || {}
    if (!info.exists || !info.size) {
      return '尚未捕获'
    }
    if (!info.has_authorization) {
      return '缺少游戏登录凭证'
    }
    const time = (info.captured_at || '').substring(11, 19)
    const age = info.age_text ? `（${info.age_text}）` : ''
    return `已捕获 ${time}${age}`
  })

  const proxyStatusText = computed(() => {
    if (!proxyReady.value) return '未启动'
    if (!proxyApplied.value) {
      return proxyError.value
        ? `系统代理未接管：${proxyError.value}`
        : '已启动，未接管系统代理'
    }
    return `运行中（仅解密抽卡接口） 127.0.0.1:${proxyPort.value}`
  })

  const statusDotClass = computed(() => (proxyReady.value && proxyApplied.value ? 'ok' : 'bad'))
  const statusShort = computed(() => {
    if (!proxyReady.value) return '代理未启动'
    if (!proxyApplied.value) return '代理未接管'
    return '代理运行中'
  })

  const statusHint = computed(() => {
    if (!proxyReady.value) {
      return '代理未启动，请重启助手'
    }
    if (!proxyApplied.value) {
      return proxyError.value
        ? `系统代理未接管：${proxyError.value}`
        : '请先在「工具」中安装证书'
    }
    if (!captureReplayable.value) {
      return '在游戏里打开「招募 · 访问详情」，再点「更新记录」'
    }
    if (captureInfo.value.stale) {
      return '如更新失败，请重新打开游戏中的「招募 · 访问详情」'
    }
    return '可更新记录'
  })

  // 等 pywebview 注入 api（页面脚本有时比后端就绪更早）
  let disposed = false
  let statusPending = false

  const applyStatus = (res, notify) => {
    if (!res || res.status !== 'success') return
    proxyReady.value = !!(res.proxy && res.proxy.ready)
    proxyApplied.value = !!(res.proxy && res.proxy.system_proxy)
    proxyError.value = (res.proxy && res.proxy.error) || ''
    proxyPort.value = res.proxy ? res.proxy.port : null
    captureInfo.value = res.capture || {}
    logPath.value = res.log_path || ''

    const stamp = captureInfo.value.captured_at || ''
    if (notify && stamp && lastSeenCapture.value && stamp !== lastSeenCapture.value) {
      toast.success('已就绪，请点「更新记录」')
    }
    if (stamp) lastSeenCapture.value = stamp
  }

  const refreshStatus = async (notify = true) => {
    if (disposed || statusPending) return
    statusPending = true
    try {
      if (!(await waitForApi()) || disposed) return
      const result = await withTimeout(window.pywebview.api.get_capture_status())
      if (!disposed) applyStatus(result, notify)
    } catch (e) {
      console.error('[ERROR] 获取状态失败:', e)
    } finally {
      statusPending = false
    }
  }

  // 用系统默认程序直接打开日志文件本身
  const openLogFile = async () => {
    if (!(await waitForApi())) return
    try {
      const res = await window.pywebview.api.open_log_file()
      if (!res || res.status !== 'success') {
        toast.error((res && res.msg) || '打开日志文件失败')
      }
    } catch (e) {
      toast.error(`打开日志文件失败: ${e.message || e}`)
    }
  }

  // ---------------- 小程序钥匙导出 ----------------
  const keyStatus = ref(null)
  const keyStatusLoading = ref(false)
  const keyUidInput = ref('')
  const keyVerifying = ref(false)
  const keyVerified = ref(null)
  const keyDialogVisible = ref(false)
  const copyingKey = ref(false)

  const keyReady = computed(() => !!(keyStatus.value && keyStatus.value.has_credential))

  const keyCaptureText = computed(() => {
    const status = keyStatus.value
    if (!status) return '读取中…'
    const capture = status.capture || {}
    if (!capture.exists) return '请在游戏中打开「招募 · 访问详情」'
    if (!status.has_credential) return '缺少游戏登录凭证'
    return `已捕获${capture.age_text ? ` ${capture.age_text}` : ''}`
  })

  const refreshKeyStatus = async () => {
    if (disposed || !(await waitForApi())) return
    keyStatusLoading.value = true
    try {
      const res = await withTimeout(window.pywebview.api.get_key_export_status())
      if (!disposed && res && res.ok !== false) keyStatus.value = res
    } catch (e) {
      console.error('[ERROR] 读取钥匙导出状态失败:', e)
    } finally {
      keyStatusLoading.value = false
    }
  }

  const startExportKey = async () => {
    if (!(await waitForApi()) || keyVerifying.value) return
    keyVerifying.value = true
    try {
      // B服钥匙需要用户补填 UID；官服不填（官服 UID 由后端向官方接口核对）
      const uid = keyUidInput.value.trim() || null
      const res = await withTimeout(window.pywebview.api.start_key_export(uid), 30000)
      if (res.status === 'success') {
        keyVerified.value = res.data
        keyDialogVisible.value = true
      } else {
        toast.error(res.msg || '导出失败')
      }
    } catch (e) {
      toast.error(`导出失败: ${e.message || e}`)
    } finally {
      keyVerifying.value = false
    }
  }

  const copyKey = async () => {
    if (!(await waitForApi()) || copyingKey.value) return
    copyingKey.value = true
    try {
      const res = await withTimeout(window.pywebview.api.copy_key_to_clipboard())
      if (res.status === 'success') {
        toast.success(res.msg)
        keyDialogVisible.value = false
      } else {
        toast.error(res.msg || '复制失败')
      }
    } catch (e) {
      toast.error(`复制失败: ${e.message || e}`)
    } finally {
      copyingKey.value = false
    }
  }

  // 游戏侧重新抓包（captured_at 变化）后，过期时间等要跟着刷新（纯本地解码，代价为零）
  watch(() => captureInfo.value.captured_at, () => refreshKeyStatus())

  // ---------------- R2 公告 ----------------
  // 只在应用打开时自动检查一次；手动点「公告」会绕过缓存强制刷新。
  let announcementPending = false

  const markAnnouncementSeen = async (announcementId) => {
    if (!announcementId || !(await waitForApi())) return
    try {
      await withTimeout(window.pywebview.api.mark_announcement_seen(announcementId))
    } catch (e) {
      console.error('[ERROR] 保存公告已读状态失败:', e)
    }
  }

  const refreshAnnouncement = async (force = false, manual = false) => {
    if (disposed || announcementPending) return
    announcementPending = true
    if (manual) announcementLoading.value = true
    try {
      if (!(await waitForApi()) || disposed) return
      const res = await withTimeout(window.pywebview.api.get_announcement(!!force), 20000)
      if (disposed) return
      if (!res || res.status !== 'success') {
        if (manual) toast.error((res && res.message) || '公告获取失败')
        return
      }
      if (manual && res.warning) toast.warning(res.warning)
      const latest = res.announcement
      if (!latest) {
        if (manual) toast.info('暂无公告')
        return
      }
      announcement.value = latest
      announcementUnread.value = !!res.unread
      const canAutoShow = !updateNoticeVisible.value && !shareDialogVisible.value && !keyDialogVisible.value
      if (manual || (res.unread && canAutoShow)) {
        announcementDialogVisible.value = true
        announcementUnread.value = false
        markAnnouncementSeen(latest.id)
      } else if (res.unread && announcementDialogVisible.value) {
        // 弹窗正开着时清单又更新了：新内容已经显示在当前弹窗里，直接记为已读。
        announcementUnread.value = false
        markAnnouncementSeen(latest.id)
      }
    } catch (e) {
      console.error('[ERROR] 获取公告失败:', e)
      if (manual) toast.error(`公告获取失败: ${e.message || e}`)
    } finally {
      announcementPending = false
      if (manual) announcementLoading.value = false
    }
  }

  const openAnnouncement = () => refreshAnnouncement(true, true)

  // 公告图片放大查看
  const lightboxVisible = ref(false)
  const lightboxIndex = ref(0)
  const openLightbox = (index) => {
    lightboxIndex.value = index
    lightboxVisible.value = true
  }

  // 显示更新通知（远端 version.json 里带 update_info 时一并展示更新说明）
  const showUpdateNotification = (latestVersion, notes = '') => {
    const detail = notes ? `\n\n更新内容：\n${notes}` : ''
    confirmDialog({
      title: '更新提示',
      message: `发现新版本 v${latestVersion}，是否更新？${detail}`,
      confirmText: '更新',
      cancelText: '稍后',
    }).then((ok) => {
      if (ok) startUpdate()
    })
  }

  // 开始更新
  const startUpdate = async () => {
    try {
      const res = await window.pywebview.api.start_update()
      if (res.status == 'success') {
        toast.success('正在启动更新器...')
        // 更新器会自动关闭主程序
      } else {
        toast.error(`启动更新失败: ${res.message || '未知错误'}`)
      }
    } catch (e) {
      console.error('[ERROR] 启动更新异常:', e)
      toast.error(`启动更新失败: ${e.message || e}`)
    }
  }

  // 加载记录列表
  const loadRecordList = async () => {
    if (!(await waitForApi()) || disposed) return

    try {
      const res = await withTimeout(window.pywebview.api.get_record_list())
      if (disposed) return
      if (res.status == 'success') {
        recordList.value = res.data || []
        console.log('[INFO] 记录列表加载成功:', res.data)
      } else {
        console.error('[ERROR] 加载记录列表失败:', res.msg)
        toast.error(`加载记录列表失败: ${res.msg}`)
      }
    } catch (e) {
      console.error('[ERROR] 加载记录列表异常:', e)
      toast.error(`加载记录列表失败: ${e.message || e}`)
    }
  }

  // ---------------- 记录互导：RawJson / MccExcel / EreJson / EreExcel ----------------
  // 导入是两步走：先选文件解析（preview），文件里没有账号信息时弹框问用户要导入到哪个 UID，
  // 再按这个 UID 合并（本地没有该账号会直接新建）。导出仍然要求先选中记录（只读那一份）。
  const exchangeBusy = ref('')
  const importTargetVisible = ref(false)
  const importTargetUids = ref([])
  let importTargetResolve = null

  const askImportTarget = (uids) => new Promise((resolve) => {
    importTargetResolve = resolve
    importTargetUids.value = Array.isArray(uids) ? uids : []
    importTargetVisible.value = true
  })
  const finishImportTarget = (uid) => {
    importTargetVisible.value = false
    const resolve = importTargetResolve
    importTargetResolve = null
    if (resolve) resolve(uid)
  }
  const onImportTargetPick = (uid) => finishImportTarget(uid)
  const onImportTargetCancel = () => finishImportTarget(null)

  const runImport = async (kind, label, reverse) => {
    if (exchangeBusy.value) return
    const api = window.pywebview?.api
    if (!api || typeof api.exchange_preview !== 'function') {
      toast.error('程序接口还没就绪，请稍后重试')
      return
    }
    exchangeBusy.value = label
    let closeLoading = toast.loading(`${label} 读取中...`)
    try {
      const preview = await api.exchange_preview(kind, !!reverse)
      if (closeLoading) { closeLoading(); closeLoading = null }
      if (!preview) {
        toast.error(`${label} 没有返回结果，请重试`)
        return
      }
      if (preview.status === 'cancelled') return
      if (preview.status !== 'success') {
        toast.error(preview.message || `${label} 读取失败`, 6000)
        return
      }

      let target = preview.uid || ''
      if (!target) {
        target = await askImportTarget(recordList.value || [])
        if (!target) return
      }

      closeLoading = toast.loading(`${label} 导入中...`)
      const res = await api.exchange_import(kind, preview.file, target, !!reverse)
      if (closeLoading) { closeLoading(); closeLoading = null }
      if (!res) {
        toast.error(`${label} 没有返回结果，请重试`)
        return
      }
      if (res.status !== 'success') {
        toast.error(res.message || `${label} 失败`, 6000)
        return
      }
      let message = res.message || `${label} 完成`
      if (preview.hint && !message.includes(preview.hint)) message += preview.hint
      toast.success(message, 9000)
      await loadRecordList()
      selectedRecordId.value = res.uid
      await importRecordInternal(res.uid)
      // 导入是"想看这个号的数据"，直接切回总览，不把人留在工具页
      view.value = 'overview'
    } catch (e) {
      console.error(`[ERROR] ${label} 失败:`, e)
      toast.error(`${label} 失败: ${e.message || e}`)
    } finally {
      if (closeLoading) closeLoading()
      exchangeBusy.value = ''
    }
  }

  const runExport = async (label, apiName) => {
    if (!selectedRecordId.value) {
      toast.warning('先在顶部选择一条抽卡记录')
      return
    }
    if (exchangeBusy.value) return
    const api = window.pywebview?.api
    if (!api || typeof api[apiName] !== 'function') {
      toast.error('程序接口还没就绪，请稍后重试')
      return
    }
    exchangeBusy.value = label
    let closeLoading = toast.loading(`${label} 处理中...`)
    try {
      const res = await api[apiName](selectedRecordId.value)
      if (closeLoading) { closeLoading(); closeLoading = null }
      if (!res) {
        toast.error(`${label} 没有返回结果，请重试`)
        return
      }
      if (res.status === 'cancelled') return
      if (res.status !== 'success') {
        toast.error(res.message || `${label} 失败`, 6000)
        return
      }
      toast.success(res.message || `${label} 完成`, 7000)
    } catch (e) {
      console.error(`[ERROR] ${label} 失败:`, e)
      toast.error(`${label} 失败: ${e.message || e}`)
    } finally {
      if (closeLoading) closeLoading()
      exchangeBusy.value = ''
    }
  }

  const importRawJson = (reverse) => runImport(
    'raw_json', reverse ? '导入RawJson(时间倒序)' : '导入RawJson', !!reverse
  )
  const importMccExcel = () => runImport('mcc_excel', '导入MccExcel', false)
  const importEreJson = () => runImport('ere_json', '导入EreJson', false)
  const importEreExcel = () => runImport('ere_excel', '导入EreExcel', false)
  const exportRawJson = () => runExport('导出RawJson', 'export_raw_json')
  const exportMccExcel = () => runExport('导出MccExcel', 'export_mcc_excel')

  // ---------------- 账号管理：删除某个 UID 的记录 ----------------
  const deletingUid = ref('')
  const deleteAccount = async (uid) => {
    if (deletingUid.value) return
    const ok = await confirmDialog({
      title: '删除账号记录',
      message: `确定删除 UID ${uid} 的抽卡记录吗？\n该 UID 的记录与备份文件都会删除，无法恢复。`,
      confirmText: '删除',
      cancelText: '取消',
      danger: true,
    })
    if (!ok) return
    const api = window.pywebview?.api
    if (!api || typeof api.delete_record !== 'function') {
      toast.error('程序接口还没就绪，请稍后重试')
      return
    }
    deletingUid.value = uid
    try {
      const res = await api.delete_record(uid)
      if (!res || res.status !== 'success') {
        toast.error(res?.message || '删除失败', 6000)
        return
      }
      toast.success(res.message || '删除成功')
      await loadRecordList()
      if (selectedRecordId.value !== uid) return
      const nextUid = recordList.value[0] || ''
      selectedRecordId.value = nextUid
      if (nextUid) {
        await importRecordInternal(nextUid)
      } else {
        gachaRecordStore.gacha = {
          permanent_pool: [],
          character_pool: [],
          weapon_pool: [],
          custom_character_pool: [],
          custom_weapon_pool: [],
        }
      }
    } catch (e) {
      console.error('[ERROR] 删除账号记录失败:', e)
      toast.error(`删除失败: ${e.message || e}`)
    } finally {
      deletingUid.value = ''
    }
  }

  // ---------------- 上次更新未完成的提示 ----------------
  const updateNoticeVisible = ref(false)
  const updateNotice = ref({})
  const updateNoticeText = computed(() => {
    const n = updateNotice.value || {}
    const from = n.from ? `v${n.from}` : '旧版本'
    const to = n.to ? `v${n.to}` : '新版本'
    if (n.rolled_back) {
      return `上次更新（${from} → ${to}）失败，已经自动回滚到 ${from}，当前可以正常使用。`
    }
    return `上次更新（${from} → ${to}）没有正常完成，当前程序仍然可以使用。`
  })

  const checkUpdateStatus = async () => {
    if (!(await waitForApi())) return
    let st = null
    try {
      // 必须"先读状态"，读完再让后端收尾（mark_update_ok 会把状态改成 ok，
      // 顺序反了这条提示就永远弹不出来）
      st = await withTimeout(window.pywebview.api.get_update_status())
    } catch (e) {
      console.error('[ERROR] 读取更新状态失败:', e)
      return
    }
    if (!st || !st.needs_attention) return
    updateNotice.value = st
    updateNoticeVisible.value = true
  }

  const openUpdateLog = () => {
    window.pywebview.api.open_log_file('updater')
  }

  const dismissUpdateNotice = async () => {
    updateNoticeVisible.value = false
    try {
      await window.pywebview.api.dismiss_update_status()
    } catch (e) {
      console.error('[ERROR] 忽略更新状态失败:', e)
    }
  }

  // 一键回滚：后端会拉起 updater.exe --rollback 并关掉本程序
  const rollbackUpdate = async () => {
    const ok = await confirmDialog({
      title: '回滚确认',
      message: '将回滚到上一个版本并自动重新启动程序，确定吗？',
      confirmText: '回滚',
      danger: true,
    })
    if (!ok) return
    updateNoticeVisible.value = false
    try {
      const res = await window.pywebview.api.rollback_update()
      if (!res || res.status !== 'success') {
        toast.error((res && res.msg) || '启动回滚失败')
      }
    } catch (e) {
      toast.error(`启动回滚失败: ${e.message || e}`)
    }
  }

  // 手动检查更新
  const checkUpdate = async () => {
    try {
      const res = await window.pywebview.api.get_version_info()
      if (res.status == 'success') {
        currentVersion.value = res.current_version
        if (res.has_update) {
          showUpdateNotification(res.latest_version, res.notes)
        } else {
          toast.success('当前已是最新版本')
        }
      } else {
        console.error('[ERROR] 检查更新失败:', res.message)
        toast.error(`检查更新失败: ${res.message || '未知错误'}`)
      }
    } catch (e) {
      console.error('[ERROR] 检查更新异常:', e)
      toast.error(`检查更新失败: ${e.message || e}`)
    }
  }

  // 记录选择变化时自动导入
  const onRecordChange = async (recordId) => {
    if (!recordId) return

    await importRecordInternal(recordId)
  }

  // 导入记录（内部方法）
  const importRecordInternal = async (recordId) => {
    try {
      const res = await window.pywebview.api.import_record(recordId)
      if (res.status == 'success') {
        gachaRecordStore.gacha = res.data
        // 不显示导入成功提示，因为用户可能快速切换
      } else {
        console.error('[ERROR] 导入记录失败:', res.msg)
        toast.error(res.msg)
      }
    } catch (e) {
      console.error('[ERROR] 导入记录异常:', e)
      toast.error(`导入记录失败: ${e.message || e}`)
    }
  }

  // 打开GitHub主页
  const openGitHub = async () => {
    try {
      const res = await window.pywebview.api.open_github()
      if (res.status !== 'success') {
        console.error('[ERROR] 打开GitHub主页失败:', res.message)
        toast.error(`打开GitHub主页失败: ${res.message || '未知错误'}`)
      }
    } catch (e) {
      console.error('[ERROR] 打开GitHub主页异常:', e)
      toast.error(`打开GitHub主页失败: ${e.message || e}`)
    }
  }

  const certInstalled = ref(null)
  const installingCert = ref(false)
  const certCard = ref(null)
  let certRequest = 0

  const refreshCert = async () => {
    const request = ++certRequest
    try {
      if (!(await waitForApi()) || disposed) return
      const result = await withTimeout(window.pywebview.api.check_cert_status(), 6000)
      if (request !== certRequest || disposed) return
      if (result?.status === 'success' || result?.status === 'not_generated') {
        certInstalled.value = result.installed
      }
    } catch (error) {
      console.error('查询证书状态失败', error)
    }
  }

  // out-in 切换时要等旧页面离场、新卡片挂载后才能滚动。
  const showCertCard = () => {
    const reveal = card => {
      card.focus({ preventScroll: true })
      card.scrollIntoView({ block: 'center', behavior: 'smooth' })
    }
    if (certCard.value && view.value === 'tools') {
      reveal(certCard.value)
      return
    }
    const stop = watch(certCard, card => {
      if (!card) return
      stop()
      reveal(card)
    }, { flush: 'post' })
    switchToTools()
  }

  // 更新记录
  const updateRecord = async () => {
    if (isUpdating.value) return
    isUpdating.value = true
    await Promise.all([refreshCert(), refreshStatus(false)])
    if (certInstalled.value === false) {
      isUpdating.value = false
      toast.warning('请先安装抓包证书，再更新记录')
      showCertCard()
      return
    }
    // 先确认本地有一份「可重放」的捕获：没有就直接告诉用户该做什么，
    // 而不是让他等一句和网络故障长得一模一样的失败提示
    if (!captureReplayable.value) {
      isUpdating.value = false
      toast.warning(statusHint.value)
      return
    }

    const closeLoading = toast.loading('正在获取抽卡记录...')

    try{
       const res = await window.pywebview.api.get_gacha()
       closeLoading()

       if (res.status == 'success'){
          // 新的数据结构包含uid和gacha
          gachaRecordStore.gacha = res.data.gacha

          // 自动保存记录，使用uid作为记录名称
          if (res.data.uid) {
            const uid = res.data.uid.toString()
            const saveRes = await window.pywebview.api.export_record(uid, gachaRecordStore.gacha)
            if (saveRes.status == 'success') {
              toast.success(`已更新并保存 UID ${uid} 的记录`)
              // 刷新记录列表并选中刚保存的记录
              await loadRecordList()
              selectedRecordId.value = uid
              // 磁盘上的文件是「官方新数据 + 本地旧记录」合并后的结果；
              // 上面的 gacha 只是官方半年窗口，必须回读一次，否则导入的历史记录会从界面消失
              await importRecordInternal(uid)
            } else {
              console.error('[ERROR] 自动保存记录失败:', saveRes.msg)
              toast.error(`自动保存记录失败: ${saveRes.msg}`)
            }
          } else {
            toast.warning('已获取记录，但缺少 UID，无法自动保存')
          }
       }else{
          console.error('[ERROR] 获取记录失败:', res.code, res.msg)
          toast.error(res.msg)
          // 失败原因可能来自 token 过期 / 接口变动，刷新状态让用户看到最新情况
          refreshStatus(false)
        }
   }catch (e) {
      closeLoading()
      console.error('[ERROR] 获取记录异常:', e)
      toast.error(`获取记录失败: ${e.message || e}`)
   } finally {
      isUpdating.value = false
   }
  }

  // 安装证书
  const installCert = async () => {
    if (installingCert.value) return
    installingCert.value = true
    try{
      const res = await window.pywebview.api.install_cert()
      if (res.status == 'success'){
        certInstalled.value = true
        toast.success(res.msg || '证书安装成功')
      }else{
        console.error('[ERROR] 安装证书失败:', res.msg)
        toast.error(res.msg)
      }
    }catch (e) {
      console.error('[ERROR] 安装证书异常:', e)
      toast.error(`安装证书失败: ${e.message || e}`)
    } finally {
      installingCert.value = false
      refreshCert()
    }
  }

  // 卸载证书
  const uninstallCert = async () => {
    const ok = await confirmDialog({
      title: '警告',
      message: '确定要卸载 gf2gacha_XKL 证书吗？',
      confirmText: '确定',
      danger: true,
    })
    if (!ok) return

    try {
      const res = await window.pywebview.api.uninstall_cert()
      if (res.status == 'success'){
        certInstalled.value = false
        toast.success(res.msg || '证书卸载成功')
      }else{
        console.error('[ERROR] 卸载证书失败:', res.msg)
        toast.error(res.msg)
      }
    } catch (e) {
      console.error('[ERROR] 卸载证书异常:', e)
      toast.error(`卸载证书失败: ${e.message || e}`)
    } finally {
      refreshCert()
    }
  }


  // 分享截图功能
  const shareScreenshot = async () => {
    if (!screenshotContainerRef.value) {
      toast.error('截图容器未就绪')
      return
    }

    isSharing.value = true

    try {
      await nextTick()
      // 截图和剪贴板操作全部由后端通过 evaluate_js 完成（避免大数据通过 api 参数被截断）
      const res = await window.pywebview.api.copy_image_to_clipboard()
      if (res && res.status === 'success') {
        toast.success('分享图已复制')
      } else {
        toast.error(`复制失败: ${res?.message || '未知错误'}`)
      }
    } catch (e) {
      console.error('[ERROR] 截图失败:', e)
      toast.error(`截图失败: ${e.message || e}`)
    } finally {
      isSharing.value = false
    }
  }

  // 正常刷新不打扰用户，仅提示影响五星识别的异常。
  watch(() => [ssrStore.source, ssrStore.isRefreshing], ([source, refreshing]) => {
    if (disposed || refreshing) return
    if (source === 'local-json') {
      toast.warning('五星名单未更新，可能漏算新角色或武器')
    } else if (source === 'error') {
      toast.error('无法加载五星数据')
    }
  })

  // 组件挂载时加载数据
  onMounted(async () => {
    // 无论初始化成功还是失败，都必须把遮罩关掉，否则界面会一直转圈没法用
    let source = 'error'
    try {
      // 加载记录列表
      loadRecordList()

      refreshCert()
      window.addEventListener('focus', refreshCert)
      // 状态轮询：代理是否就绪 / 有没有抓到游戏请求
      refreshStatus(false)
      statusTimer = setInterval(() => refreshStatus(true), 3000)

      // 钥匙导出的无网络预览（捕获状态 / 渠道 / 过期时间）
      refreshKeyStatus()

      // 加载SSR数据（前端主动控制）
      source = await ssrStore.loadData()
      preloadGachaImages()
    } catch (e) {
      console.error('[ERROR] 初始化失败:', e)
      toast.error(`初始化失败: ${e.message || e}`)
    } finally {
      // 关闭遮罩
      isLoading.value = false
      // 上次更新没走完的话先提示用户（必须排在收尾之前，否则状态会被改成 ok）
      await checkUpdateStatus()
      // 界面确实起来了 -> 通知后端收尾更新流程（写 ok + 清理回滚备份/临时文件）
      try {
        await withTimeout(window.pywebview.api.mark_update_ok(), 10000)
      } catch (e) {
        console.error('[ERROR] 收尾更新流程失败:', e)
      }
    }

    if (source === 'error' && !ssrStore.isRefreshing) {
      toast.error('无法加载五星数据')
    }

    refreshAnnouncement(false)
  })

  onUnmounted(() => {
    disposed = true
    window.removeEventListener('focus', refreshCert)
    if (statusTimer) clearInterval(statusTimer)
    clearTimeout(prefetchTimer)
    ssrStore.stopRefresh()
  })

</script>

<style src="./styles/desktop.css"></style>
<style>
  /* ---------- Tools / systems ---------- */
  .cert-card:focus { outline: 2px solid #e4a52c; outline-offset: 3px; }
  .tools-view { display: flex; flex-direction: column; gap: 0; }
  .tools-intro {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 24px;
    padding: 2px 0 18px;
    border-bottom: 1px solid var(--paper-line);
  }
  .system-ready {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 150px;
    padding: 9px 12px;
    background: var(--paper-0);
    border: 1px solid var(--paper-line);
  }
  .system-ready div { display: flex; flex-direction: column; gap: 3px; }
  .system-ready strong { color: var(--text-1); font-size: 11.5px; font-weight: 650; }
  .tools-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 14px;
    margin-top: 16px;
  }
  .tool-card {
    position: relative;
    min-width: 0;
    padding: 18px 19px 16px;
    background: var(--paper-0);
    border: 1px solid var(--paper-line);
    box-shadow: var(--shadow-panel);
  }
  .tool-card:first-child,
  .tool-card:last-child { grid-column: 1 / -1; }
  /* 社区视图：卡片宽度写死，避免结果卡片出现/消失时网格重新排布（原截图里「每日任务」右侧留空） */
  .community-grid > .tool-card { grid-column: auto; }
  .community-grid > .tool-card.is-wide { grid-column: 1 / -1; }
  /* 竖排信息（账号 / 执行结果）：标签定宽、值紧跟其后，不贴右边缘 */
  .status-rows--inline .status-row { align-items: baseline; }
  .status-rows--inline .status-label { width: 84px; flex: none; }
  .status-rows--inline .status-value { flex: 1; min-width: 0; white-space: normal; overflow-wrap: anywhere; }
  /* 任务 / 兑换（半宽卡）：名称在左、数值贴右，才好扫读 */
  .status-rows--split .status-row { align-items: center; }
  .status-rows--split .status-label { width: auto; flex: 1 1 auto; min-width: 0; }
  .status-rows--split .status-value { flex: none; white-space: nowrap; }
  .tool-head {
    display: flex;
    align-items: center;
    gap: 9px;
    margin-bottom: 9px;
    padding-right: 48px;
  }
  .tool-head h3 {
    margin: 0;
    color: #171a1c;
    font-size: 16px;
    font-weight: 750;
    letter-spacing: 0.5px;
  }
  .tool-icon { color: var(--signal); }
  .tool-desc {
    margin: 0 0 14px;
    max-width: 780px;
    color: var(--text-3);
    font-size: 11.5px;
    line-height: 1.75;
  }
  .tool-actions { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; margin-top: 15px; }
  .account-rows { display: flex; flex-direction: column; gap: 6px; margin: 12px 0 0; padding: 0; list-style: none; }
  .account-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    border: 1px solid #cdc6b8;
    border-radius: var(--radius-control);
    background: rgba(246, 243, 235, 0.55);
  }
  .account-uid {
    font: 12px/1 var(--font-technical);
    letter-spacing: 0.4px;
    color: var(--ink-800);
  }
  .account-badge {
    flex: none;
    padding: 2px 6px;
    border: 1px solid var(--paper-line);
    border-radius: 3px;
    color: #66645e;
    font: 9px/1 var(--font-ui);
    letter-spacing: 0.4px;
  }
  .account-row .app-btn { margin-left: auto; }
  .community-error { color: var(--bad); }

  .status-rows { display: flex; flex-direction: column; gap: 8px; }
  .status-row {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
    font-size: 12.5px;
  }
  .status-label {
    width: 70px;
    flex: none;
    color: var(--text-3);
    font-size: 10.5px;
    letter-spacing: 0.35px;
  }
  .status-value { color: var(--text-1); word-break: break-all; }
  .status-value.expired { color: var(--bad); }
  .status-path { color: var(--text-2); font: 10.5px/1.6 var(--font-mono); }
  .status-hint {
    margin-top: 2px;
    padding-top: 9px;
    border-top: 1px solid #d7d1c5;
    color: var(--text-3);
    font-size: 10.5px;
    line-height: 1.65;
  }

  .key-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 9px; }
  .key-field {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 9px 11px;
    background: var(--paper-1);
    border: 1px solid #d2ccbf;
    border-left: 2px solid #9b9589;
  }
  .key-label { color: var(--text-3); font-size: 9.5px; letter-spacing: 0.4px; }
  .key-value {
    overflow: hidden;
    color: var(--text-1);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .key-value.expired { color: var(--bad); }
  .key-uid-row { display: flex; flex-direction: column; gap: 6px; margin-top: 12px; }
  .key-confirm-rows { margin-bottom: 13px; }
  .key-confirm-tip {
    margin: 0;
    padding-top: 11px;
    border-top: 1px solid var(--border);
    color: var(--text-3);
    font-size: 11.5px;
    line-height: 1.75;
  }

  /* ---------- Loading ---------- */
  .loading-overlay {
    position: fixed;
    inset: 0;
    z-index: 9999;
    display: flex;
    align-items: center;
    justify-content: center;
    background:
      repeating-linear-gradient(90deg, transparent 0 39px, rgba(255, 255, 255, 0.018) 39px 40px),
      rgba(11, 13, 15, 0.95);
    backdrop-filter: blur(7px);
    -webkit-backdrop-filter: blur(7px);
  }
  .loading-content { position: relative; display: flex; flex-direction: column; align-items: center; gap: 17px; }
  .loading-content::before {
    content: "XKL // DESKTOP TERMINAL";
    position: absolute;
    bottom: calc(100% + 18px);
    color: #696f73;
    font: 8px/1 var(--font-technical);
    letter-spacing: 1.8px;
    white-space: nowrap;
  }
  .spinner-big { width: 34px; height: 34px; border-width: 2px; color: var(--signal); }
  .loading-text { color: #aaaeb0; font-size: 11.5px; letter-spacing: 1.1px; }

  /* ---------- Offscreen share canvas: keep light and poster-like ---------- */
  .screenshot-container {
    position: fixed;
    left: -9999px;
    top: 0;
    width: auto;
    padding: 20px 24px;
    background: #fff;
    z-index: -1;
  }
  .screenshot-pools-row { display: flex; gap: 20px; align-items: flex-start; }
  .screenshot-pool-item { flex: none; width: 320px; }
  .screenshot-pool-title { font-size: 18px; margin: 0; }
  .share-metrics {
    display: flex;
    background: #f5f7fa;
    border-radius: 12px;
    padding: 10px 0;
    margin: 0 0 14px;
    color: #60616a;
    font-size: 12px;
    text-align: center;
  }
  .share-metrics > div { flex: 1; }
  .share-metrics strong { display: block; font-size: 18px; color: #1d1d1f; margin-top: 3px; }

  .share-pool-list { display: flex; flex-direction: column; gap: 8px; }
  .share-pool-list .app-check {
    width: 100%;
    padding: 9px 11px;
    border: 1px solid var(--border);
    background: var(--bg-panel-soft);
  }
  .share-pool-name { font-size: 12.5px; }
  .share-pool-empty { margin-left: 4px; color: var(--text-3); font-size: 10.5px; }

  .update-notice p { margin: 0 0 10px; color: var(--text-1); font-size: 12.5px; line-height: 1.75; }
  .update-notice-error { color: #b42318 !important; }
  .update-notice-tip { color: var(--text-3) !important; font: 10px/1.6 var(--font-mono); word-break: break-all; }

  /* ---------- Announcement ---------- */
  .announcement-header {
    position: relative;
    padding: 4px 42px 8px 0;
    border-top: 3px solid var(--signal);
  }
  .announcement-kicker {
    display: flex;
    align-items: center;
    gap: 8px;
    color: #858a8d;
    font: 8.5px/1 var(--font-technical);
    letter-spacing: 1.6px;
  }
  .announcement-kicker-line { width: 6px; height: 6px; background: var(--signal); }
  .announcement-close {
    position: absolute;
    top: -2px;
    right: -6px;
    width: 29px;
    height: 29px;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
  }
  .announcement-close:hover { border-color: var(--border); background: var(--bg-hover); color: var(--text-1); }
  .announcement-title {
    margin-top: 12px;
    color: var(--text-1);
    font: 750 23px/1.35 var(--font-ui);
    letter-spacing: 0.8px;
  }
  .announcement-meta { margin-top: 7px; color: var(--text-3); font: 10px/1 var(--font-mono); }
  .announcement-content {
    max-height: 54vh;
    overflow-y: auto;
    padding-top: 16px;
    overscroll-behavior: contain;
  }
  .announcement-copy {
    color: var(--text-1);
    font-size: 13px;
    line-height: 1.9;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .announcement-images { display: flex; flex-direction: column; gap: 14px; margin-top: 18px; }
  .announcement-image {
    width: 100%;
    max-height: 500px;
    object-fit: contain;
    border: 1px solid var(--border);
    background: var(--bg-panel-soft);
    cursor: zoom-in;
  }

  .back-to-top {
    position: fixed;
    right: 28px;
    bottom: 24px;
    z-index: 20;
    width: 42px;
    height: 42px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
    padding: 0;
    color: #eeeae0;
    background: #191d21;
    border: 1px solid #4b5257;
    border-top: 2px solid var(--signal);
    border-radius: var(--radius-control);
    box-shadow: 0 8px 22px rgba(20, 20, 18, 0.28);
    cursor: pointer;
    transition: transform 0.18s ease, border-color 0.18s ease, background 0.18s ease;
  }
  .back-to-top .app-icon { transform: rotate(180deg); color: var(--signal-hi); }
  .back-to-top span { color: #8b9296; font: 7px/1 var(--font-technical); letter-spacing: 0.7px; }
  .back-to-top:hover { transform: translateY(-2px); background: #22272b; border-color: var(--signal); }
  .back-to-top:focus-visible { outline: 2px solid var(--signal); outline-offset: 2px; }
  .backtop-enter-active, .backtop-leave-active { transition: opacity 0.2s ease, transform 0.2s ease; }
  .backtop-enter-from, .backtop-leave-to { opacity: 0; transform: translateY(8px); }
  /* ---------- Motion ---------- */
  .view-shift-enter-active,
  .view-shift-leave-active { transition: opacity 0.16s ease, transform 0.16s ease; }
  .view-shift-enter-from { opacity: 0; transform: translateY(7px); }
  .view-shift-leave-to { opacity: 0; transform: translateY(-4px); }
  @keyframes section-reveal {
    from { opacity: 0; transform: translateY(-5px); }
    to { opacity: 1; transform: translateY(0); }
  }

</style>

<style scoped>
.community-profile { display: flex; flex-direction: column; }
.community-profile .tool-actions { margin-top: auto; padding-top: 12px; }
.sign-actions { display: flex; align-items: center; gap: 10px; margin-left: auto; }
.shop-footer { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; border-top: 1px solid var(--paper-line); padding-top: 14px; color: var(--text-2); font-size: 13px; }
.shop-footer .redeem-primary { margin-left: auto; min-width: 176px; height: 42px; font-size: 15px; font-weight: 700; box-shadow: 0 4px 12px #0069ec30; }
.shop-footer .redeem-primary:disabled { opacity: .65; box-shadow: none; }
@media (max-width: 920px) { .tools-grid.community-grid { grid-template-columns: 1fr; } }
.shop-auto { display: inline-flex; align-items: center; gap: 5px; font-size: 13px; cursor: pointer; accent-color: var(--signal); }
.shop-balance { margin-left: auto; font-size: 15px; color: var(--signal); }
.shop-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(135px, 1fr)); gap: 10px; margin: 8px 0 14px; }
.shop-item {
  position: relative; display: grid; gap: 9px; width: 100%; padding: 22px 5px 12px;
  background: linear-gradient(145deg, #ffffff0b, transparent); color: var(--text-1);
  border: 1px solid var(--border); border-radius: 7px; cursor: pointer; transition: background-color .15s;
}
.shop-item strong, .shop-item small { font-variant-numeric: tabular-nums; }
.shop-item strong { color: var(--signal); }
.shop-item small { color: var(--text-2); }
.shop-item:disabled { filter: grayscale(1); opacity: .5; cursor: default; }
.shop-item:hover:enabled, .shop-item[aria-pressed=true] { border-color: var(--signal); }
.shop-item[aria-pressed=true] { background-color: #e9b95721; box-shadow: inset 0 0 0 1px var(--signal); }
.shop-item[aria-pressed=true]::after {
  content: '✓'; position: absolute; top: 0; right: 0; width: 24px; line-height: 20px;
  border-radius: 0 6px 0 9px; background: var(--signal); color: #17191b; font-weight: bold;
}
.shop-slot select { width: 100%; margin-top: 4px; padding: 4px; color: var(--text-1); background: var(--paper-0); border: 1px solid var(--border); }
</style>
