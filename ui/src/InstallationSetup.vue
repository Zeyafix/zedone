<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import { isTauri, invoke } from "@tauri-apps/api/core";
import { CommandClient, httpTransport, ipcTransport, prepare } from "../../client/commands";
import { intentionStore } from "./intention-store";
import type { components } from "../../api/schema";
import { maintenanceCredential } from "./maintenance-api";
import validateResponse from "../../api/validate-response.js";

type SetupCommand = components["schemas"]["SetupCommand"];
type SetupView = components["schemas"]["SetupView"];
const emit = defineEmits<{ initialized: [] }>();
const store = () => intentionStore("installation-setup");
const transport = isTauri() ? ipcTransport(invoke, maintenanceCredential) : httpTransport(location.origin + "/", maintenanceCredential);
const view = ref<SetupView>();
const busy = ref(false);
const message = ref("");
const confirmed = ref(false);
let active = true;
let inspection: AbortController | undefined;

function accept(value: SetupView) {
  if (!active) return;
  view.value = value;
  confirmed.value = false;
  if (value.phase === "initialized") emit("initialized");
}

async function inspect(): Promise<SetupView> {
  const controller = new AbortController();
  inspection = controller;
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const read = (async () => {
      const owner = await maintenanceCredential(controller.signal);
      const operation = "installation.setup";
      const body = JSON.stringify({ id: Array.from(crypto.getRandomValues(new Uint8Array(16))), operation, parameters: { action: "inspect" } });
      const response = await transport({ subject: owner.subject, operation, body }, controller.signal);
      if (!validateResponse(response, operation) || response.status !== "ok") throw new Error("setup_unconfirmed");
      return response.result as SetupView;
    })();
    return await Promise.race([read, new Promise<never>((_, reject) => {
      timer = setTimeout(() => { controller.abort(); reject(new Error("unavailable")); }, 10_000);
    })]);
  } finally {
    clearTimeout(timer);
    controller.abort();
    if (inspection === controller) inspection = undefined;
  }
}

async function run(command: SetupCommand) {
  if (busy.value) return;
  busy.value = true;
  message.value = "";
  try {
    if (command.action === "inspect") {
      accept(await inspect());
      return;
    }
    const owner = await maintenanceCredential();
    const id = await prepare(owner.subject, "installation.setup", command, store());
    await deliver(id);
  } catch {
    message.value = "Результат не подтверждён. Проверьте состояние настройки.";
  } finally {
    busy.value = false;
  }
}

async function deliver(id: string) {
  const delivery = await new CommandClient(store(), transport).deliver(id);
  if (delivery.status !== "completed" || delivery.response.status !== "ok") {
    if (delivery.response?.status === "error" && !["unavailable", "outcome_unknown"].includes(delivery.response.error.code)) {
      await store().remove(id);
    }
    throw new Error("setup_unconfirmed");
  }
  accept(delivery.response.result as SetupView);
}

async function retry() {
  if (busy.value) return;
  busy.value = true;
  try {
    const pending = view.value;
    if (!pending?.initialization || !pending.pending_expected) throw new Error("missing_initialization");
    const owner = await maintenanceCredential();
    const id = pending.initialization.map(byte => byte.toString(16).padStart(2, "0")).join("");
    const parameters: SetupCommand = { action: "initialize", confirmed: true, expected: pending.pending_expected };
    const operation = "installation.setup";
    await store().save(id, { subject: owner.subject, operation, body: JSON.stringify({ id: pending.initialization, operation, parameters }) });
    await deliver(id);
  } catch {
    message.value = "Повтор не подтверждён. Проверьте состояние настройки.";
  } finally {
    busy.value = false;
  }
}
onMounted(() => run({ action: "inspect" }));
onUnmounted(() => { active = false; inspection?.abort(); });
</script>

<template>
  <section class="settings-section" aria-labelledby="setup-title" :aria-busy="busy">
    <h2 id="setup-title">Первоначальная настройка доступа</h2>
    <template v-if="view?.phase === 'available'">
      <p>Создайте локального администратора, чтобы добавлять пространства и управлять доступом на этом устройстве.</p>
      <label><input v-model="confirmed" type="checkbox" :disabled="busy"> Подтверждаю создание администратора</label>
      <button class="primary-link" :disabled="busy || !confirmed" @click="run({ action: 'initialize', expected: view.version, confirmed: true })">Создать администратора</button>
    </template>
    <template v-else-if="view?.phase === 'pending'">
      <p>Настройка начата. Можно повторить исходную команду. Отмена доступна до записи прав.</p>
      <button :disabled="busy" @click="retry">Повторить исходную команду</button>
      <button v-if="view.initialization" :disabled="busy" @click="run({ action: 'cancel', expected: view.version, initialization: view.initialization })">Отменить настройку</button>
    </template>
    <p v-else-if="view?.phase === 'initialized'">Первоначальный доступ уже выдан. Для восстановления локального доступа обратитесь к действующему администратору.</p>
    <p v-else-if="view?.phase === 'blocked'">Первоначальная выдача доступа для этой установки недоступна.</p>
    <p v-if="message" role="status">{{ message }}</p>
    <button v-if="message || view?.phase === 'pending'" :disabled="busy" @click="run({ action: 'inspect' })">Проверить состояние настройки</button>
  </section>
</template>
