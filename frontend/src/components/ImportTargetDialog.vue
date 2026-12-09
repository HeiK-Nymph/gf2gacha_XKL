<template>
  <AppDialog
    :model-value="props.modelValue"
    title="导入到哪个账号"
    width="440px"
    :close-on-click-outside="false"
    @update:model-value="onVisibleChange"
  >
    <p class="import-desc">
      这个文件里没有账号信息。选择本地已保存的 UID，或直接输入目标 UID；
      本地还没有这个账号时，会先新建记录再导入。
    </p>
    <div class="import-field">
      <span class="import-label">本地记录</span>
      <AppSelect
        :model-value="picked"
        :options="props.uids"
        placeholder="选择本地 UID"
        @update:model-value="onPick"
      />
    </div>
    <div class="import-field">
      <span class="import-label">手动输入</span>
      <input
        v-model="manual"
        class="app-input"
        placeholder="游戏 UID（4-32 位数字）"
        inputmode="numeric"
        maxlength="32"
        @keyup.enter="submit"
        @input="errorText = ''"
      />
    </div>
    <p v-if="errorText" class="import-error">{{ errorText }}</p>
    <template #footer>
      <AppButton variant="ghost" @click="cancel">取消</AppButton>
      <AppButton variant="primary" :disabled="!target" @click="submit">
        导入到 {{ target || '…' }}
      </AppButton>
    </template>
  </AppDialog>
</template>

<script setup>
import { computed, ref, watch } from 'vue'
import AppButton from '../ui/AppButton.vue'
import AppDialog from '../ui/AppDialog.vue'
import AppSelect from '../ui/AppSelect.vue'

const props = defineProps({
  modelValue: { type: Boolean, default: false },
  uids: { type: Array, default: () => [] },
})
const emit = defineEmits(['update:modelValue', 'confirm', 'cancel'])

const picked = ref('')
const manual = ref('')
const errorText = ref('')

watch(() => props.modelValue, (open) => {
  if (open) {
    picked.value = ''
    manual.value = ''
    errorText.value = ''
  }
})

const target = computed(() => (manual.value || '').trim() || picked.value || '')

const onPick = (value) => {
  picked.value = value || ''
  if (picked.value) manual.value = ''
}

const onVisibleChange = (value) => {
  if (!value) cancel()
}

const submit = () => {
  const value = target.value.trim()
  if (!value) {
    errorText.value = '请选择或输入一个 UID'
    return
  }
  if (!/^[0-9A-Za-z_:\-]{1,64}$/.test(value)) {
    errorText.value = 'UID 只能包含数字、字母、下划线、冒号、中划线'
    return
  }
  if (!/^\d{4,32}$/.test(value)) {
    errorText.value = 'UID 一般是 4-32 位数字，请确认后再导入'
    return
  }
  emit('confirm', value)
  emit('update:modelValue', false)
}

const cancel = () => {
  emit('cancel')
  emit('update:modelValue', false)
}
</script>

<style scoped>
.import-desc {
  margin: 0 0 14px;
  color: var(--ink-600, #4a4a4a);
  font-size: 12.5px;
  line-height: 1.65;
}
.import-field {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 10px;
}
.import-label {
  flex: none;
  width: 64px;
  color: var(--ink-500, #6b6b6b);
  font-size: 12px;
}
.import-field :deep(.app-select) {
  flex: 1;
  min-width: 0;
}
.import-field .app-input {
  flex: 1;
  min-width: 0;
}
.import-error {
  margin: 4px 0 0;
  color: var(--danger, #b3261e);
  font-size: 12px;
}
</style>
