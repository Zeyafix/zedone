<script setup lang="ts">
import license from "../../LICENSE?raw";
import terms from "../../packaging/legal/CC-BY-NC-SA-4.0.txt?raw";
import { ref } from "vue";
import services from "../../packaging/legal/ANDROID-SERVICES.txt?raw";
const notices = ref<string | null>(null);
const loading = ref(false);
const failed = ref(false);
async function loadNotices() {
  if (notices.value !== null || loading.value) return;
  loading.value = true;
  failed.value = false;
  try {
    const response = await fetch(new URL("legal/THIRD_PARTY_NOTICES.txt", location.href));
    if (!response.ok) throw new Error("notices_unavailable");
    notices.value = await response.text();
  } catch { failed.value = true; }
  finally { loading.value = false; }
}
function toggleNotices(event: Event) {
  if ((event.target as HTMLDetailsElement).open) void loadNotices();
}
</script>

<template>
  <section class="settings-section" aria-labelledby="licenses-title">
    <h2 id="licenses-title">Лицензии и сторонние компоненты</h2>
    <p>Собственный код и документация ZeDone: CC BY-NC-SA 4.0. Лицензия программы не распространяется на ваши пространства и карточки.</p>
    <details>
      <summary>Лицензия ZeDone</summary>
      <pre>{{ license }}{{ "\n" }}{{ terms }}</pre>
    </details>
    <details @toggle="toggleNotices">
      <summary>Уведомления сторонних компонентов</summary>
      <p v-if="loading" role="status">Загружаем уведомления…</p>
      <p v-else-if="failed" role="alert">Не удалось открыть уведомления. <button @click="loadNotices">Повторить</button></p>
      <pre v-else-if="notices !== null">{{ notices }}</pre>
    </details>
    <details>
      <summary>Сервисы сканирования QR на Android</summary>
      <pre>{{ services }}</pre>
    </details>
  </section>
</template>

<style scoped>
pre { white-space: pre-wrap; overflow-wrap: anywhere; font-size: 0.85rem; max-block-size: 60vh; overflow: auto; }
summary { cursor: pointer; padding-block: 0.5rem; }
</style>
