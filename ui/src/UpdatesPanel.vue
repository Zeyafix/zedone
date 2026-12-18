<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import { isTauri } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { inspectUpdates, pendingUpdates, prepareUpdate, deliverUpdate, forgetUpdate, type UpdateView, type UpdateCommand } from "./updates-api";

defineProps<{ settings: boolean }>();
const view = ref<UpdateView>();
const originalVersion = ref<UpdateView["version"]>();
const busy = ref(false);
const error = ref("");
const notice = ref("");
const pending = ref<string[]>([]);
const automatic = ref(true);
const channel = ref<"stable" | "nightly">("stable");
const status = { never: "Проверка ещё не выполнялась", checking: "Проверяем GitHub Releases…", current: "Новых версий в выбранном канале нет", available: "Доступна новая версия", failed: "Не удалось проверить обновления" };
const failures = { network: "Нет ответа от GitHub. Проверьте подключение к сети.", invalid_feed: "GitHub вернул неподходящие сведения о выпусках.", rate_limited: "GitHub временно ограничил запросы. Повторите позже.", interrupted: "Предыдущая проверка была прервана. Повторите её." };
let timer: ReturnType<typeof setTimeout> | undefined;
let disposed = false;
let refreshTask: Promise<void> | undefined;
const date = (ms: number | null) => ms ? new Date(ms).toLocaleString() : "ещё не было";
async function refresh(reset = false): Promise<void> {
  if (disposed) return;
  if (refreshTask) { await refreshTask; if (reset) return refresh(true); return; }
  const task = load(reset); refreshTask = task;
  try { await task; } finally { refreshTask = undefined; }
}
async function load(reset: boolean) {
  try {
    const state = await inspectUpdates();
    if (disposed) return;
    view.value = state;
    if (reset) { automatic.value = state.automatic; channel.value = state.channel; originalVersion.value = state.version; }
    pending.value = await pendingUpdates();
  } catch (cause) {
    if (!disposed) error.value = cause instanceof Error && cause.message === "access_denied" ? "Для настроек обновлений нужны административные права этой установки." : "Сведения об обновлениях недоступны. Работу с пространствами можно продолжить.";
  } finally {
    clearTimeout(timer);
    if (!disposed) timer = setTimeout(() => { void refresh(); }, view.value?.status === "checking" ? 1000 : 30_000);
  }
}
async function execute(command: UpdateCommand) {
  busy.value = true; error.value = ""; notice.value = "";
  try { const id = await prepareUpdate(command); await deliverUpdate(id); await refresh(true); if (command.action === "configure") notice.value = "Настройки обновлений сохранены."; }
  catch (cause) { error.value = cause instanceof Error && cause.message === "stale_state" ? "Настройки изменились. Обновите сведения и сохраните выбор снова." : "Действие не подтверждено. Проверьте сведения и незавершённый запрос."; pending.value = await pendingUpdates(); }
  finally { busy.value = false; }
}
async function retry(id: string) {
  busy.value = true; error.value = "";
  try { await deliverUpdate(id); await refresh(true); }
  catch { error.value = "Повтор не подтверждён. Сохранённый запрос не менялся."; }
  finally { busy.value = false; }
}
async function forget(id: string) {
  await forgetUpdate(id); pending.value = await pendingUpdates(); await refresh(true);
}
async function openRelease(event: MouseEvent) {
  if (!isTauri()) return;
  event.preventDefault();
  const url = view.value?.release?.url;
  if (url) try { await openUrl(url); } catch { error.value = "Не удалось открыть страницу выпуска."; }
}
onMounted(() => { void refresh(true); });
onUnmounted(() => { disposed = true; clearTimeout(timer); });
</script>

<template>
  <section v-if="settings" class="settings-section" aria-labelledby="updates-title" :aria-busy="busy">
    <h2 id="updates-title">Обновления</h2>
    <p>Проверка GitHub Releases раз в сутки при работающем приложении. Скачивание и установка — вручную.</p>
    <template v-if="view">
      <p>Установлено: {{ view.installed_version }} · {{ view.installation_channel }}</p>
      <form @submit.prevent="execute({ action: 'configure', automatic, channel, expected: originalVersion! })">
        <fieldset class="update-fields" :disabled="busy || pending.length > 0">
          <legend>Проверка новых версий</legend>
          <label class="update-automatic"><input v-model="automatic" type="checkbox" @change="notice = ''" /> Проверять автоматически</label>
          <label class="field">Канал обновлений
            <select v-model="channel" @change="notice = ''"><option value="stable">Стабильные версии</option><option value="nightly">Стабильные и предварительные nightly</option></select>
          </label>
          <p v-if="channel === 'nightly'">Предварительные версии могут содержать ошибки. Выбор канала не меняет установленную программу и её данные.</p>
          <p v-else>Предварительные выпуски исключены. Возврат в этот канал не устанавливает более старую версию.</p>
          <button type="submit">Сохранить настройки обновлений</button>
        </fieldset>
      </form>
      <p role="status">{{ status[view.status] }}<template v-if="view.failure">. {{ failures[view.failure] }}</template></p>
      <p v-if="view.last_success_ms">Последняя успешная проверка: {{ date(view.last_success_ms) }}. Эти сведения могут устареть.</p>
      <p v-if="view.release">Версия {{ view.release.version }} · {{ view.release.channel }}.
        <a :href="view.release.url" target="_blank" rel="noopener noreferrer" @click="openRelease">Открыть выпуск на GitHub</a>
      </p>
      <p v-if="view.manual_after_ms > Date.now()">Следующая ручная проверка доступна после {{ date(view.manual_after_ms) }}.</p>
      <button :disabled="busy || view.status === 'checking' || pending.length > 0 || view.manual_after_ms > Date.now()" @click="execute({ action: 'check' })">Проверить обновления</button>
      <button :disabled="busy" @click="error = ''; refresh(true)">Обновить сведения</button>
    </template>
    <button v-else :disabled="busy" @click="error = ''; refresh(true)">Получить сведения об обновлениях</button>
    <p v-if="notice" role="status">{{ notice }}</p>
    <p v-if="error" role="alert">{{ error }}</p>
    <div v-for="id in pending" :key="id">
      <p>Есть неподтверждённое действие с настройками обновлений. Повтор использует исходные параметры; удаление запроса не отменяет уже выполненное действие.</p>
      <button :disabled="busy" @click="retry(id)">Повторить сохранённый запрос</button>
      <button :disabled="busy" @click="forget(id)">Удалить сохранённый запрос</button>
    </div>
  </section>
  <section v-else-if="view?.status === 'available' && view.release" class="connection-panel" aria-label="Новая версия ZeDone">
    <p role="status">Доступна ZeDone {{ view.release.version }}. <a href="#/settings">Открыть настройки обновлений</a></p>
  </section>
</template>

<style scoped>
.update-fields { display: grid; gap: 1rem; min-width: 0; }
.update-fields label { display: grid; gap: .5rem; }
.update-fields .update-automatic { display: flex; align-items: center; }
.update-fields select { width: 100%; max-width: 100%; min-width: 0; }
.update-fields p { margin: 0; }
</style>
