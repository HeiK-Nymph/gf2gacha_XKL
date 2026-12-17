<template>
  <button
    type="button"
    class="app-btn"
    :class="[variant, size, { 'is-loading': loading, 'is-disabled': disabled || loading }]"
    :disabled="disabled || loading"
    :aria-busy="loading || undefined"
  >
    <span v-if="loading" class="app-spinner" />
    <slot />
  </button>
</template>

<script setup>
defineProps({
  variant: { type: String, default: 'quiet' }, // primary | warning | quiet | ghost | danger
  size: { type: String, default: 'md' },       // md | sm
  loading: { type: Boolean, default: false },
  disabled: { type: Boolean, default: false },
})
</script>

<style scoped>
.app-btn {
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 7px;
  border: 1px solid transparent;
  border-radius: var(--radius-control);
  font-family: var(--font-ui);
  font-size: 13px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
  user-select: none;
  transition: background 0.15s ease, border-color 0.15s ease, color 0.15s ease, transform 0.08s ease, box-shadow 0.15s ease;
}
.app-btn:active:not(.is-disabled) { transform: translateY(1px); }
.app-btn.is-disabled { cursor: not-allowed; opacity: 0.45; }
.app-btn:focus-visible { box-shadow: 0 0 0 2px var(--bg-panel), 0 0 0 4px var(--signal); outline: none; }
.app-btn .app-spinner { width: 12px; height: 12px; }

.app-btn.md { height: 38px; padding: 0 15px; }
.app-btn.sm { height: 30px; padding: 0 11px; font-size: 12px; }

.app-btn.warning { background: #fff1bc; border-color: #eac45e; color: #704500; }
.app-btn.warning:hover:not(.is-disabled) { background: #ffe494; border-color: #dba634; }
.app-btn.primary {
  background: var(--signal);
  border-color: var(--signal);
  color: #fff;
}
.app-btn.primary:hover:not(.is-disabled) { background: var(--signal-hi); border-color: var(--signal-hi); }
.app-btn.primary:focus-visible { box-shadow: 0 0 0 2px var(--bg-panel), 0 0 0 4px var(--signal-hi); }

.app-btn.quiet {
  background: var(--button-quiet-bg);
  border-color: var(--button-quiet-border);
  color: var(--text-1);
}
.app-btn.quiet:hover:not(.is-disabled) { background: var(--paper-3); border-color: transparent; }

.app-btn.ghost {
  background: transparent;
  border-color: transparent;
  color: var(--text-2);
}
.app-btn.ghost:hover:not(.is-disabled) { background: var(--bg-hover); color: var(--text-1); }
.app-btn.ghost.active { color: var(--signal); background: var(--signal-soft); }

.app-btn.danger {
  background: rgba(217, 81, 67, 0.1);
  border-color: rgba(217, 81, 67, 0.4);
  color: var(--bad);
}
.app-btn.danger:hover:not(.is-disabled) { background: rgba(217, 81, 67, 0.18); border-color: rgba(217, 81, 67, 0.62); }
</style>