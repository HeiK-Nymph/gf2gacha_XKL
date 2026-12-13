<template>
  <div class="share-metrics">
    <div>平均出金<strong>{{ pool.avgSSR }}</strong></div>
    <template v-if="!pool.isPermanent">
      <div>平均 UP<strong>{{ pool.avgUp }}</strong></div>
      <div>小保底歪率<strong>{{ pool.rarity[5] ? pool.waiRate + '%' : '—' }}</strong></div>
    </template>
  </div>
  <div v-if="!compact" class="analytics-chart-row">
      <div class="donut-wrap" :aria-label="`${pool.label}星级分布`">
        <svg class="donut" viewBox="0 0 120 120" role="img" :class="{ scanning: hoveredKey !== null }">
          <circle class="donut-track" cx="60" cy="60" r="43" />
          <circle
            v-for="segment in donutSegments"
            :key="segment.key"
            class="donut-segment"
            :class="{ active: hoveredKey === segment.key, muted: hoveredKey !== null && hoveredKey !== segment.key }"
            cx="60"
            cy="60"
            r="43"
            tabindex="0"
            :stroke="segment.color"
            :stroke-dasharray="segment.dasharray"
            :stroke-dashoffset="segment.dashoffset"
            :aria-label="`${legends.find((item) => item.key === segment.key)?.label} ${legends.find((item) => item.key === segment.key)?.percent}`"
            @mouseenter="hoveredKey = segment.key"
            @mouseleave="hoveredKey = null"
            @focus="hoveredKey = segment.key"
            @blur="hoveredKey = null"
          />
        </svg>
        <div class="donut-center">
          <transition name="donut-value" mode="out-in">
            <div :key="hoveredLegend ? hoveredLegend.key : 'total'" class="donut-center-content">
              <strong>{{ hoveredLegend ? hoveredLegend.percent : pool.total }}</strong>
              <span>{{ hoveredLegend ? `${hoveredLegend.label} · ${hoveredLegend.count}` : '总抽数' }}</span>
            </div>
          </transition>
        </div>
      </div>
      <div class="analytics-legend">
        <div
          v-for="legend in legends"
          :key="legend.key"
          class="legend-row"
          :class="{ active: hoveredKey === legend.key, muted: hoveredKey !== null && hoveredKey !== legend.key }"
          tabindex="0"
          @mouseenter="hoveredKey = legend.key"
          @mouseleave="hoveredKey = null"
          @focus="hoveredKey = legend.key"
          @blur="hoveredKey = null"
        >
          <span class="legend-name"><i :style="{ background: legend.color }" />{{ legend.label }}</span>
          <strong>{{ legend.count }}</strong><small>{{ legend.percent }}</small>
        </div>
      </div>
    </div>

</template>

<script setup>
import { computed, ref } from 'vue'
const props = defineProps({ compact: Boolean, pool: { type: Object, required: true } })
const pool = computed(() => props.pool)
const hoveredKey = ref(null)
const COLORS = { 5: '#ffac28', 4: '#a38aeb', 3: '#0071e3' }
const LABELS = { 5: '五星', 4: '四星', 3: '三星' }
const CIRCUMFERENCE = 2 * Math.PI * 43
const totalRarity = computed(() => {
  const rarity = props.pool.rarity || { 5: 0, 4: 0, 3: 0 }
  return (rarity[5] || 0) + (rarity[4] || 0) + (rarity[3] || 0)
})
const donutSegments = computed(() => {
  let offset = 0
  return [5, 4, 3].map((key) => {
    const length = totalRarity.value ? ((props.pool.rarity?.[key] || 0) / totalRarity.value) * CIRCUMFERENCE : 0
    const segment = { key, color: COLORS[key], dasharray: `${Math.max(0, length - 2)} ${CIRCUMFERENCE}`, dashoffset: -offset }
    offset += length
    return segment
  })
})
const legends = computed(() => [5, 4, 3].map((key) => {
  const count = props.pool.rarity?.[key] || 0
  return { key, label: LABELS[key], color: COLORS[key], count, percent: `${totalRarity.value ? ((count / totalRarity.value) * 100).toFixed(1) : '0.0'}%` }
}))
const hoveredLegend = computed(() => legends.value.find((item) => item.key === hoveredKey.value) || null)
</script>

<style scoped>
small, .donut-center span { font-size: 12px; color: #68686e; }
.analytics-chart-row { display: grid; grid-template-columns: min(40%, 126px) minmax(0,1fr); align-items: center; gap: 8px; margin-bottom: 8px; container-type: inline-size; }
.donut-wrap { position: relative; aspect-ratio: 1; }
.donut { display: block; width: 100%; transform: rotate(-90deg); }
.donut-track, .donut-segment { fill: none; stroke-width: 12; }
.donut-track { stroke: #edf0f5; }
.donut-segment { outline: none; transition: stroke-width .15s, opacity .15s; }
.donut-segment.active { stroke-width: 16; }
.donut-segment.muted { opacity: .28; }
.donut-center { position: absolute; inset: 0; display: grid; place-items: center; text-align: center; pointer-events: none; }
.donut-center strong { display: block; font-size: clamp(18px, 7cqi, 28px); letter-spacing: -.04em; }
.scanning + .donut-center strong { font-size: 18px; }
.legend-row { display: grid; grid-template-columns: 1fr auto 48px; align-items: center; gap: 6px; padding: 9px 0; text-align: right; }
.legend-row.active { color: #0071e3; }
.legend-row:focus-visible { outline: 2px solid #0071e3; }
.legend-name { display: flex; align-items: center; gap: 6px; white-space: nowrap; }
.legend-name i { width: 9px; height: 9px; border-radius: 50%; }
@container (max-width: 270px) {
  .legend-row { font-size: 12px; gap: 2px; grid-template-columns: 1fr auto 44px; }
  .donut-center strong, .scanning + .donut-center strong { font-size: 14px; }
}
</style>
