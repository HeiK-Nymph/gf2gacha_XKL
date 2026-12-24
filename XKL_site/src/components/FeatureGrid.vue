<script setup>
import { ArrowUpRight, BarChart3, Images, ScanLine } from '@lucide/vue'

const features = [
  {
    icon: ScanLine,
    title: '查询记录',
    desc: '电脑版通过代理获取记录，安卓和 iOS 版使用游戏账号登录。',
  },
  {
    icon: BarChart3,
    title: '五池统计',
    desc: '分池查看总抽数、当前垫抽和每次出金所用的抽数。',
  },
  {
    icon: Images,
    title: '分享统计图',
    desc: '将抽卡统计导出为图片，保存到本机或分享给好友。',
  },
]
</script>

<template>
  <section id="features" class="section features">
    <div class="shell">
      <h2 class="section-title">功能</h2>
      <div class="feature-grid">
        <article v-for="feature in features" :key="feature.title" class="feature">
          <div class="feature-top">
            <span class="feature-icon"><component :is="feature.icon" :size="20" :stroke-width="2" /></span>
            <ArrowUpRight class="feature-arrow" :size="18" :stroke-width="2" />
          </div>
          <h3 class="feature-title">{{ feature.title }}</h3>
          <p class="feature-desc">{{ feature.desc }}</p>
        </article>
      </div>
    </div>
  </section>
</template>

<style scoped>
.section-head {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 40px;
  margin-bottom: 40px;
}

.section-title {
  margin-top: 14px;
  font-size: clamp(26px, 3.2vw, 38px);
  line-height: 1.2;
  font-weight: 800;
  letter-spacing: -0.01em;
}

.section-lead {
  max-width: 38ch;
  text-align: right;
}

.feature-grid {
  margin-top: 24px;
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px;
}

.feature {
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 24px;
  border: 1px solid var(--stroke);
  border-radius: var(--r-md);
  background: var(--surface);
  transition: border-color 0.2s var(--ease), transform 0.2s var(--ease);
}

.feature:hover {
  border-color: var(--stroke-strong);
  transform: translateY(-2px);
}

.feature-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.feature-icon {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 42px;
  height: 42px;
  border-radius: var(--r-sm);
  background: var(--accent-soft);
  color: var(--accent);
}

.feature-arrow {
  color: var(--text-faint);
}

.feature-index {
  color: var(--text-faint);
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.08em;
}

.feature-title {
  font-size: 20px;
  line-height: 1.35;
  font-weight: 700;
  white-space: pre-line;
}

.feature-desc {
  color: var(--text-dim);
  font-size: 14px;
  white-space: pre-line;
}

@media (max-width: 900px) {
  .section-head {
    flex-direction: column;
    align-items: flex-start;
    gap: 16px;
  }

  .section-lead {
    text-align: left;
  }

  .feature-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
