<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import { DialogRoot, DialogPortal, DialogOverlay, DialogContent, DialogTitle, DialogDescription, DialogClose } from "reka-ui";
import { inspectCleanup, pendingCleanup, prepareCleanup, deliverCleanup, forgetCleanup, cleanupError, type CleanupView, type CleanupCommand } from "./installation-cleanup-api";
import { inspectMaintenance, prepareMaintenance, deliverMaintenance, maintenanceError } from "./maintenance-api";
import { resetIntentionStore } from "./intention-store";

const props = defineProps<{ settings: boolean; ready: boolean }>();
const emit = defineEmits<{ mode: [ready: boolean]; active: [active: boolean] }>();
const state = ref<CleanupView>();
const working = ref(false);
const copies = ref(false);
const busy = ref(false);
const error = ref("");
const pending = ref<string[]>([]);
const open = ref(false);
const confirmed = ref(false);
const phase = computed(() => state.value?.plan?.phase);
const active = computed(() => ["preparing", "prepared", "applying"].includes(phase.value ?? ""));
const blocked = computed(() => busy.value || pending.value.length > 0);
const visible = computed(() => props.settings || active.value || state.value && !state.value.normal_ready && phase.value === "completed");
const amount = (bytes: number) => new Intl.NumberFormat("ru", { maximumFractionDigits: 1 }).format(bytes < 1024 ? bytes : bytes / 1024) + (bytes < 1024 ? " Б" : " КиБ");
const kind = (value: string) => ({ working_data: "Рабочие данные", automatic_copy: "Автоматическая копия", problem_state: "Сохранённое проблемное состояние", recovery_candidate: "Подготовленные данные восстановления" } as Record<string, string>)[value] ?? value;
async function refresh() {
  state.value = await inspectCleanup();
  pending.value = await pendingCleanup();
  emit("active", active.value);
  emit("mode", state.value.normal_ready);
  const epoch = state.value.reset_epoch;
  if (epoch && localStorage.getItem("zedone-cleanup-epoch") !== epoch && pending.value.length === 0) {
    if (await resetIntentionStore(epoch)) location.reload();
  }
}
async function load() {
  busy.value = true;
  try { await refresh(); } catch (cause) { if (state.value || props.settings) error.value = cleanupError(cause); }
  finally { busy.value = false; }
}
async function perform(command: CleanupCommand) {
  if (blocked.value) return;
  busy.value = true; error.value = "";
  try {
    const id = await prepareCleanup(command);
    await deliverCleanup(id);
    open.value = false;
    if (command.action !== "prepare") { working.value = false; copies.value = false; }
  } catch (cause) { error.value = cleanupError(cause); }
  finally {
    try { await refresh(); } catch { pending.value = await pendingCleanup(); }
    busy.value = false;
  }
}
function prepareSelection() {
  if (!state.value) return;
  const selection = phase.value === "preparing" && state.value.plan ? state.value.plan.selection : { working_data: working.value, automatic_copies: copies.value };
  return perform({ action: "prepare", selection, expected: state.value.version });
}
function ask() { confirmed.value = false; open.value = true; }
async function apply() {
  if (!state.value?.plan || !confirmed.value) return;
  await perform({ action: phase.value === "applying" ? "continue" : "apply", plan: state.value.plan.id, expected: state.value.version, confirm_final_loss: true });
}
async function repeat(id: string) {
  if (busy.value) return;
  busy.value = true; error.value = "";
  try { await deliverCleanup(id); open.value = false; }
  catch (cause) { error.value = cleanupError(cause); }
  finally { try { await refresh(); } catch { pending.value = await pendingCleanup(); } busy.value = false; }
}
async function forget(id: string) { await forgetCleanup(id); pending.value = await pendingCleanup(); }
async function reopen() {
  if (blocked.value) return;
  busy.value = true; error.value = "";
  try {
    const current = await inspectMaintenance();
    const id = await prepareMaintenance({ action: "retry", expected: current.version });
    await deliverMaintenance(id);
    await refresh();
    location.reload();
  } catch (cause) { error.value = maintenanceError(cause); }
  finally { busy.value = false; }
}
onMounted(load);
watch(() => [props.settings, props.ready], () => { if (!busy.value && (props.settings || props.ready)) void load(); });
</script>

<template>
  <section v-if="visible" class="settings-section installation-cleanup" aria-labelledby="installation-cleanup-title" :aria-busy="busy">
    <h2 id="installation-cleanup-title">Очистка этой установки</h2>
    <p>Выберите рабочие данные и автоматические копии независимо друг от друга. Ручные экспорты, посторонние файлы и данные других установок и устройств сохраняются.</p>
    <p>Подготовка покажет состав и приостановит работу с пространствами и обмен до подтверждения или отмены.</p>
    <p v-if="error" class="preference-error" role="alert">{{ error }}</p>
    <div v-for="id in pending" :key="id" class="maintenance-pending">
      <p>Есть действие очистки с неподтверждённым результатом.</p>
      <button :disabled="busy" @click="repeat(id)">Проверить результат очистки</button>
      <button :disabled="busy" @click="forget(id)">Убрать запрос очистки из списка</button>
      <p>Удаление запроса из списка не отменяет начатую очистку. Подготовку можно отменить отдельно, начатое удаление — продолжить.</p>
    </div>
    <button class="text-button" :disabled="busy" @click="load">Обновить состав очистки</button>
    <template v-if="state">
    <fieldset :disabled="blocked || active">
      <legend>Что очистить</legend>
      <label class="access-choice"><input v-model="working" type="checkbox" /><span>Удалить рабочие данные этой установки</span></label>
      <p>Пространства, история, корзина, настройки, незавершённые локальные действия и выданные доступы.</p>
      <label class="access-choice"><input v-model="copies" type="checkbox" /><span>Удалить автоматические копии этой установки</span></label>
    </fieldset>
    <button v-if="!active" :disabled="blocked || !working && !copies" @click="prepareSelection">Подготовить очистку</button>
    <template v-if="state.plan && active">
      <h3>{{ phase === "preparing" ? "Подготовка не завершена" : phase === "applying" ? "Очистка начата" : "Состав очистки подготовлен" }}</h3>
      <p>Рабочие данные: {{ state.plan.selection.working_data ? "удалить" : "сохранить" }}. Автоматические копии: {{ state.plan.selection.automatic_copies ? "удалить" : "сохранить" }}.</p>
      <p v-if="phase === 'preparing'">Удаление ещё не началось. Повторите подготовку или отмените её.</p>
      <template v-else>
        <p>Объём файлов: {{ amount(state.plan.total_bytes) }}. Удалено файлов: {{ state.plan.removed_files }}.</p>
        <p v-if="!state.plan.items.length">Управляемые файлы для выбранной очистки не найдены.</p>
        <details v-for="(item, index) in state.plan.items" :key="index" class="maintenance-artifact">
          <summary>{{ kind(item.kind) }} · {{ item.files.length }} файлов · {{ amount(item.bytes) }}</summary>
          <p>{{ item.location }}</p>
          <ul><li v-for="file in item.files" :key="file">{{ file }}</li></ul>
        </details>
        <p v-if="state.plan.preserved_unknown_files">Неучтённые члены, обнаруженные при подготовке: {{ state.plan.preserved_unknown_files }}. Они не включены в очистку.</p>
      </template>
      <div class="maintenance-actions">
        <button v-if="phase === 'preparing'" :disabled="blocked" @click="prepareSelection">Повторить подготовку очистки</button>
        <button v-else :disabled="blocked" @click="ask">{{ phase === "applying" ? "Продолжить очистку" : "Подтвердить очистку" }}</button>
        <button v-if="phase !== 'applying'" :disabled="blocked" @click="perform({ action: 'cancel', plan: state.plan.id, expected: state.version })">Отменить подготовку очистки</button>
      </div>
    </template>
    <p v-if="phase === 'cancelled'" role="status">Подготовка отменена. Файлы не удалены.</p>
    <template v-if="phase === 'completed'">
      <p role="status">Подтверждённый состав очищен.</p>
      <p v-if="state.plan?.selection.working_data">Прежние рабочие данные и выданные доступы больше не используются. Минимальная запись о результате остаётся для безопасной проверки повторных команд.</p>
      <button v-if="!state.normal_ready && state.plan?.selection.working_data" :disabled="blocked" @click="reopen">Открыть пространства после очистки</button>
    </template>
    <DialogRoot v-model:open="open"><DialogPortal><DialogOverlay class="dialog-overlay" /><DialogContent class="action-dialog maintenance-dialog">
      <DialogTitle>{{ phase === "applying" ? "Продолжить окончательную очистку?" : "Очистить выбранные данные окончательно?" }}</DialogTitle>
      <DialogDescription>Будет удалён показанный состав файлов этой установки. Восстановить их средствами ZeDone после удаления нельзя, если нет другого источника. Последняя копия принудительно не сохраняется. Выбранные копии удаляются независимо от рабочих данных; ручные экспорты, посторонние файлы и другие устройства не очищаются.</DialogDescription>
      <p v-if="state.plan?.selection.working_data">Локальные настройки и незавершённые действия в интерфейсе этой установки также будут сброшены.</p>
      <label class="access-choice"><input v-model="confirmed" type="checkbox" /><span>Понимаю риск потери последней копии и подтверждаю показанный состав</span></label>
      <p v-if="error" class="preference-error" role="alert">{{ error }}</p>
      <div class="maintenance-actions"><button :disabled="!confirmed || blocked" @click="apply">{{ phase === "applying" ? "Продолжить окончательную очистку" : "Очистить окончательно" }}</button><DialogClose :disabled="busy">Отмена</DialogClose></div>
    </DialogContent></DialogPortal></DialogRoot>
    </template>
  </section>
</template>
