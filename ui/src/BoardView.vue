<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { VueDraggable, type DraggableEvent } from "vue-draggable-plus";
import { DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from "reka-ui";
import CardsList from "./CardsList.vue";
import ColumnPositionDialog from "./ColumnPositionDialog.vue";
import { cardTitle, columnConflict, dragOptions, movableCard, objectTitle, placementConflict, type MoveTarget, type Placement } from "./board-order";
import { createMutation, deliverMutation, errorMessage, mutationCredential, read, type Card, type Column, type Space } from "./workspace-api";

const props = defineProps<{ space: Space; columns: Column[]; cards: Card[]; tags: ReadonlyMap<string, string>; blocked: boolean; trash: boolean; cardTrash: boolean; refresh: () => Promise<void> }>();
const emit = defineEmits<{
  open: [action: { kind: "card.read" | "card.trash" | "card.restore"; target: Card } | { kind: "card.create"; space: string; column: string } | { kind: "column.rename" | "column.resolve_name" | "column.trash" | "column.restore" | "column.resolve_deletion"; target: Column }, event: Event];
  lock: [value: boolean];
}>();
const groups = ref<{ conflicts: boolean; items: Column[] }[]>([]);
const positionDialog = ref<InstanceType<typeof ColumnPositionDialog>>();
const positionBusy = ref(false);
function resetColumns() {
  groups.value = [true, false].map(conflicts => ({ conflicts, items: props.columns.filter(item => (item.state === "conflicted" || item.positions.length !== 1) === conflicts) }));
}
const reset = ref(0), working = ref(false), dragging = ref(false), dialog = ref(false);
const message = ref(""), failure = ref("");
const intent = ref<MoveTarget>(), subject = ref<string>();
const destination = ref(""), before = ref("");
const choices = shallowRef<Column[]>([]), notes = shallowRef<Card[]>([]);
let alive = true;
let opener: HTMLElement | undefined;
let dragged: MoveTarget | undefined;
let dragIdentity: Promise<string | undefined> | undefined;
const enabled = computed(() => !props.trash && !props.cardTrash && !props.blocked && props.space.state === "active");
const writable = (item: Column | Space) => item.state === "active";
const locked = computed(() => working.value || dragging.value || dialog.value || positionBusy.value);
watch(locked, value => emit("lock", value), { flush: "sync" });
onBeforeUnmount(() => { alive = false; emit("lock", false); });
watch(() => props.columns, () => { if (!dragging.value) resetColumns(); }, { immediate: true });
const cardsByColumn = computed(() => {
  const grouped = new Map<string, Card[]>();
  for (const item of props.cards) {
    if (placementConflict(item)) continue;
    const id = item.columns[0];
    if (!id) continue;
    const list = grouped.get(id);
    if (list) list.push(item);
    else grouped.set(id, [item]);
  }
  return grouped;
});
const emptyCards: Card[] = [];
const columnCards = (id: string) => cardsByColumn.value.get(id) ?? emptyCards;
const neighbours = computed(() => {
  const current = intent.value;
  return current?.kind === "column.move"
    ? choices.value.filter(item => item.positions.length === 1 && item.column !== current.target.column).map(item => ({ id: item.column, label: objectTitle(item) }))
    : notes.value.filter(item => !placementConflict(item) && item.columns[0] === destination.value && item.card !== current?.target.card)
      .map(item => ({ id: item.card, label: cardTitle(item) }));
});
watch(destination, () => { before.value = ""; });
function focusTarget(target: MoveTarget | undefined) {
  const selector = target?.kind === "card.move" ? `[data-card="${target.target.card}"] .move-card` : `[data-column="${target?.target.column}"] .move-column`;
  const button = document.querySelector<HTMLButtonElement>(selector);
  if (button && !button.disabled) button.focus({ preventScroll: true });
  else if (opener?.isConnected) opener.focus({ preventScroll: true });
}
function restoreFocus(event: Event) { event.preventDefault(); focusTarget(intent.value); }
async function open(next: MoveTarget, event: Event) {
  if (!enabled.value || locked.value) return;
  working.value = true; failure.value = ""; message.value = ""; opener = ((event.target instanceof Element ? event.target.closest("button") : null) ?? event.currentTarget) as HTMLElement;
  try {
    const credential = await mutationCredential();
    const target: MoveTarget = next.kind === "card.move"
      ? { kind: next.kind, target: await read("card.read", { space: props.space.space, card: next.target.card }) }
      : { kind: next.kind, target: await read("column.read", { space: props.space.space, column: next.target.column }) };
    if (!alive || !enabled.value) return;
    if (target.kind === "card.move" ? !movableCard(target.target) : columnConflict(target.target)) throw new Error("conflict");
    intent.value = target; subject.value = credential.subject;
    choices.value = props.columns.filter(item => writable(item)); notes.value = [...props.cards];
    destination.value = target.kind === "card.move" ? target.target.columns[0]! : target.target.column;
    before.value = ""; dialog.value = true;
  } catch (cause) { failure.value = errorMessage(cause); }
  finally { working.value = false; }
}
async function move(target: MoveTarget, placement: Placement, identity?: string) {
  if (!alive || !enabled.value || working.value) return;
  const fromDialog = dialog.value;
  working.value = true; message.value = ""; failure.value = "";
  try {
    const id = target.kind === "card.move"
      ? await createMutation(target.kind, { space: target.target.space, card: target.target.card, expected: target.target.version, column: placement.column, before: placement.before }, identity)
      : await createMutation(target.kind, { space: target.target.space, column: target.target.column, expected: target.target.version, before: placement.before }, identity);
    const result = await deliverMutation(id);
    if (result.status === "completed") { message.value = "Перемещение сохранено. Вернуть прежнее место можно новым перемещением."; dialog.value = false; }
    else failure.value = result.reason === "identity_changed" ? errorMessage(new Error("identity_changed"))
      : result.response?.status === "error" ? errorMessage(new Error(result.response.error.code))
        : "Перемещение не подтверждено. Проверьте исходное действие в списке незавершённых действий.";
  } catch (cause) {
    failure.value = cause instanceof DOMException ? "Не удалось сохранить действие на устройстве. Запрос не отправлен." : errorMessage(cause);
  } finally {
    if (alive) await props.refresh();
    working.value = false;
    await nextTick();
    if (alive && fromDialog && !dialog.value) focusTarget(target);
  }
}
function start(event: DraggableEvent, kind: MoveTarget["kind"]) {
  if (!enabled.value || locked.value) return;
  const target = kind === "card.move" ? props.cards.find(item => item.card === event.item.dataset.card) : props.columns.find(item => item.column === event.item.dataset.column);
  if (!target) return;
  dragged = kind === "card.move" ? { kind, target: target as Card } : { kind, target: target as Column };
  dragIdentity = mutationCredential().then(value => value.subject, () => undefined);
  dragging.value = true;
}
async function end(event: DraggableEvent) {
  const target = dragged; dragged = undefined;
  const identity = dragIdentity; dragIdentity = undefined;
  const windowStart = Number(event.to.dataset.windowStart ?? 0);
  await nextTick();
  resetColumns(); reset.value++;
  dragging.value = false;
  if (!target || !alive || event.newDraggableIndex === undefined || event.from === event.to && event.oldDraggableIndex === event.newDraggableIndex) return;
  const column = target.kind === "card.move" ? event.to.dataset.column : target.target.column;
  if (!column) return;
  const originalSubject = await identity;
  if (!originalSubject) { failure.value = errorMessage(new Error("credential_unavailable")); return; }
  let before: string | null;
  if (target.kind === "card.move") {
    const targetCards = columnCards(column);
    const oldIndex = targetCards.findIndex(item => item.card === target.target.card);
    const offset = oldIndex >= 0 && oldIndex < windowStart ? windowStart - 1 : windowStart;
    const candidates = targetCards.filter(item => item.card !== target.target.card).map(item => item.card);
    before = candidates[offset + event.newDraggableIndex] ?? null;
  } else {
    const candidates = props.columns.filter(item => item.positions.length === 1 && item.column !== target.target.column).map(item => item.column);
    before = candidates[event.newDraggableIndex] ?? null;
  }
  await move(target, { column, before }, originalSubject);
}
</script>

<template>
  <p v-if="enabled" class="object-note board-help">Тяните за ручку ⠿; на телефоне сначала удерживайте её. За текст можно прокручивать. Кнопка «Переместить» позволяет выбрать место без жеста.</p>
  <p v-if="message" role="status">{{ message }}</p>
  <p v-if="failure && !dialog" role="alert" class="action-error">{{ failure }}</p>
  <section v-for="group in groups" :key="String(group.conflicts)" :aria-label="group.conflicts ? 'Конфликты' : undefined">
  <h3 v-if="group.conflicts && group.items.length">Конфликты</h3>
  <VueDraggable v-model="group.items" class="column-board" role="region" :aria-label="group.conflicts ? 'Спорные колонки' : 'Колонки'" tabindex="0" v-bind="dragOptions"
    direction="horizontal" handle=".column-handle" draggable=".column-panel" filter=".move-locked" :prevent-on-filter="false"
    :disabled="!enabled || working || dialog || positionBusy || group.conflicts" @start="start($event, 'column.move')" @end="end">
    <section v-for="item in group.items" :key="item.column" class="column-panel" :class="{ 'move-locked': columnConflict(item) }" :data-column="item.column" :aria-label="objectTitle(item)">
      <div class="column-heading"><button v-if="enabled && !columnConflict(item)" class="column-handle drag-handle" :aria-label="`Переместить: ${objectTitle(item)}`" title="Удерживайте для перетаскивания или нажмите, чтобы выбрать место" @click="open({ kind: 'column.move', target: item }, $event)">⠿</button><h3 tabindex="-1">{{ objectTitle(item) }}</h3></div>
      <p v-if="item.state === 'conflicted'" class="object-note">{{ item.deletion_groups.includes('purged') ? 'После очистки пришли новые данные.' : 'Удаление колонки конфликтует с изменениями.' }} Карточки доступны для просмотра.</p>
      <p v-else-if="columnConflict(item) && item.state !== 'trashed'" class="object-note">Есть конфликт. Варианты названия: {{ item.names.map(value => value || 'Без названия').join(' / ') }}. Изменения самой колонки недоступны до разрешения; при споре названия или позиции работа с карточками продолжается.</p>
      <p class="object-note">{{ item.state === 'trashed' ? 'В корзине' : item.empty ? 'Пока без карточек' : 'Есть содержимое' }}</p>
      <template v-if="!trash">
        <CardsList :cards="columnCards(item.column)" :tags="tags" :blocked="blocked || working || dialog || positionBusy" :readonly="!writable(space) || !writable(item)" :movable="!cardTrash" :column="item.column" :group="`cards-${space.space}`" :reset="reset"
          @open="(action, event) => emit('open', action, event)" @move="(card, event) => open({ kind: 'card.move', target: card }, event)" @start="start($event, 'card.move')" @end="end" />
        <p v-if="cardTrash && !columnCards(item.column).length" class="object-note">В корзине нет карточек этой колонки.</p>
        <button v-if="!cardTrash" class="create-card" :disabled="blocked || locked || !writable(space) || !writable(item)" @click="emit('open', { kind: 'card.create', space: space.space, column: item.column }, $event)">Создать карточку</button>
      </template>
      <div class="column-actions">
        <button v-if="item.state === 'conflicted' && !item.deletion_groups.includes('purged')" class="resolve-column-deletion" :disabled="blocked || locked || !writable(space)" @click="emit('open', { kind: 'column.resolve_deletion', target: item }, $event)">Разрешить удаление</button>
        <button v-if="item.state === 'active' && item.positions.length > 1 && !cardTrash" class="resolve-column-position" :disabled="blocked || locked || space.state !== 'active'" @click="positionDialog?.open(item, $event)">Разрешить позицию</button>
        <button v-if="item.state === 'active' && item.names.length > 1" class="resolve-column-name" :disabled="blocked || locked || space.state !== 'active'" @click="emit('open', { kind: 'column.resolve_name', target: item }, $event)">Разрешить название</button>
        <button v-if="!trash && !cardTrash" class="move-column" :disabled="!enabled || locked || columnConflict(item)" @click="open({ kind: 'column.move', target: item }, $event)">Переместить колонку</button>
        <button v-if="item.state === 'active'" class="rename-column" :disabled="blocked || locked || !writable(space) || columnConflict(item)" @click="emit('open', { kind: 'column.rename', target: item }, $event)">Переименовать</button>
        <button :disabled="blocked || locked || !writable(space) || columnConflict(item)" @click="emit('open', { kind: item.state === 'trashed' ? 'column.restore' : 'column.trash', target: item }, $event)">{{ item.state === 'trashed' ? 'Восстановить' : 'В корзину' }}</button>
      </div>
    </section>
  </VueDraggable>
  </section>
  <ColumnPositionDialog ref="positionDialog" :columns="columns" :blocked="blocked || working || dialog || space.state !== 'active'" :refresh="refresh" @lock="positionBusy = $event" />
  <DialogRoot v-model:open="dialog"><DialogPortal><DialogOverlay class="dialog-overlay" />
    <DialogContent class="action-dialog move-dialog" @close-auto-focus="restoreFocus">
      <div class="dialog-header"><DialogTitle>{{ intent?.kind === 'card.move' ? 'Переместить карточку' : 'Переместить колонку' }}</DialogTitle><DialogClose data-workspace-dialog-close aria-label="Закрыть перемещение">Закрыть</DialogClose></div>
      <DialogDescription>Выберите место для «{{ intent?.kind === 'card.move' ? cardTitle(intent.target) : intent ? objectTitle(intent.target) : '' }}». Вернуть прежнее место можно новым перемещением.</DialogDescription>
      <form @submit.prevent="intent && move(intent, { column: destination, before: before || null }, subject)">
        <label v-if="intent?.kind === 'card.move'" class="name-field">Колонка<select v-model="destination" name="column" :disabled="working || blocked"><option v-for="item in choices" :key="item.column" :value="item.column">{{ objectTitle(item) }}</option></select></label>
        <label class="name-field">Место<select v-model="before" name="before" :disabled="working || blocked"><option value="">В конец</option><option v-for="item in neighbours" :key="item.id" :value="item.id">Перед: {{ item.label }}</option></select></label>
        <p v-if="failure" role="alert" class="action-error">{{ failure }}</p>
        <div class="dialog-actions"><DialogClose type="button">Отмена</DialogClose><button type="submit" class="primary-button" :disabled="!enabled || working">{{ working ? 'Сохраняем…' : 'Переместить' }}</button></div>
      </form>
    </DialogContent>
  </DialogPortal></DialogRoot>
</template>
