<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { VueDraggable, type DraggableEvent } from "vue-draggable-plus";
import type { Card } from "./workspace-api";
import TagNames from "./TagNames.vue";
import { cardTitle, dragOptions, movableCard, placementConflict } from "./board-order";

const WINDOW_THRESHOLD = 60;
const WINDOW_SIZE = 24;
const OVERSCAN = 8;
const DEFAULT_ROW_HEIGHT = 240;

const props = defineProps<{ cards: Card[]; tags: ReadonlyMap<string, string>; blocked: boolean; readonly?: boolean; movable?: boolean; resolvePlacement?: (card: Card) => boolean; column?: string; group?: string; reset?: number }>();
const emit = defineEmits<{
  open: [action: { kind: "card.read" | "card.trash" | "card.restore"; target: Card }, event: Event];
  move: [card: Card, event: Event]; start: [event: DraggableEvent]; end: [event: DraggableEvent];
  resolve: [card: Card, event: Event];
}>();

const presented = shallowRef<Card[]>([]);
const visibleSlice = shallowRef<Card[]>([]);
const windowStart = ref(0);
const rowHeight = ref(DEFAULT_ROW_HEIGHT);
let scrollRaf = 0;

const isWindowed = computed(() => presented.value.length > WINDOW_THRESHOLD);
const windowEnd = computed(() => isWindowed.value ? Math.min(presented.value.length, windowStart.value + WINDOW_SIZE) : presented.value.length);
const windowEndCard = computed(() => isWindowed.value ? presented.value[windowEnd.value]?.card ?? "" : "");
const listStyle = computed(() => {
  if (!isWindowed.value) return undefined;
  const top = windowStart.value * rowHeight.value;
  const bottom = Math.max(0, presented.value.length - windowEnd.value) * rowHeight.value;
  return { paddingTop: `${top + 4}px`, paddingBottom: `${bottom + 4}px` };
});

function syncSlice() {
  if (!isWindowed.value) {
    visibleSlice.value = [...presented.value];
  } else {
    const maxStart = Math.max(0, presented.value.length - WINDOW_SIZE);
    if (windowStart.value > maxStart) windowStart.value = maxStart;
    visibleSlice.value = presented.value.slice(windowStart.value, windowEnd.value);
  }
}

watch(() => [props.cards, props.reset], () => {
  presented.value = [...props.cards];
  syncSlice();
}, { immediate: true });

watch(windowStart, syncSlice);

onBeforeUnmount(() => {
  if (scrollRaf) cancelAnimationFrame(scrollRaf);
});

const cardsById = computed(() => new Map(presented.value.map(card => [card.card, card])));

function cardExcerpt(descriptions: string[]): string {
  const joined = descriptions.join("\n\n");
  const maxChars = 360;
  const maxLines = 6;
  let lines = 1;
  let cut = joined.length;
  for (let i = 0; i < joined.length; i++) {
    if (joined.charCodeAt(i) === 10) {
      lines++;
      if (lines > maxLines) { cut = i; break; }
    }
    if (i >= maxChars) { cut = i; break; }
  }
  if (cut >= joined.length) return joined;
  if (cut > 0 && joined.charCodeAt(cut - 1) >= 0xd800 && joined.charCodeAt(cut - 1) <= 0xdbff) cut--;
  return `${joined.slice(0, cut).trimEnd()}…`;
}

function onScroll(event: Event) {
  if (!isWindowed.value || scrollRaf) return;
  const target = event.currentTarget;
  if (!(target instanceof HTMLElement)) return;
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0;
    const first = target.firstElementChild;
    if (first instanceof HTMLElement && first.offsetHeight > 0 && rowHeight.value === DEFAULT_ROW_HEIGHT) {
      rowHeight.value = Math.min(380, Math.max(140, first.offsetHeight + 12));
    }
    const maxStart = Math.max(0, presented.value.length - WINDOW_SIZE);
    const nextStart = Math.max(0, Math.min(maxStart, Math.floor(target.scrollTop / rowHeight.value) - OVERSCAN));
    if (nextStart === 0 || nextStart === maxStart || Math.abs(nextStart - windowStart.value) >= 2) {
      windowStart.value = nextStart;
    }
  });
}

function onListClick(event: MouseEvent) {
  if (props.blocked || !(event.target instanceof Element)) return;
  const button = event.target.closest<HTMLButtonElement>("button[data-card-action]");
  if (!button || button.matches(":disabled")) return;
  const item = button.closest<HTMLElement>("[data-card]");
  const card = item?.dataset.card ? cardsById.value.get(item.dataset.card) : undefined;
  if (!card) return;
  const kind = button.dataset.cardAction;
  if (kind === "read") emit("open", { kind: "card.read", target: card }, event);
  else if (kind === "move") emit("move", card, event);
  else if (kind === "resolve") emit("resolve", card, event);
  else if (kind === "lifecycle") emit("open", { kind: card.state === "trashed" ? "card.restore" : "card.trash", target: card }, event);
}
</script>

<template>
  <fieldset :disabled="!isWindowed && blocked" :aria-busy="blocked || undefined" class="cards-fieldset" :class="{ 'cards-blocked': isWindowed && blocked }">
    <VueDraggable v-model="visibleSlice" tag="ul" class="cards-list" :class="{ 'movable-cards': movable, 'large-cards': isWindowed }" :style="listStyle" aria-label="Карточки" :data-column="column" :data-window-end-card="windowEndCard"
      v-bind="dragOptions" :group="group" handle=".card-handle" draggable=".card-note" filter=".move-locked" :prevent-on-filter="false"
      :disabled="!movable || blocked || readonly" @scroll.passive="onScroll" @click="onListClick" @start="emit('start', $event)" @end="emit('end', $event)">
      <li v-for="card in visibleSlice" :key="card.card" v-memo="[card, tags, readonly, movable, resolvePlacement]" class="card-note" :class="{ 'move-locked': !movableCard(card) }" :data-card="card.card">
        <button v-if="movable && movableCard(card)" class="card-handle drag-handle" data-card-action="move" :disabled="readonly" :aria-label="`Переместить: ${cardTitle(card)}`" title="Удерживайте для перетаскивания или нажмите, чтобы выбрать место">⠿</button>
        <button class="card-title" data-card-action="read">{{ card.titles.length === 1 ? card.titles[0] : 'Конфликт заголовков' }}</button>
        <p v-if="card.descriptions.some(text => text.length)" class="card-excerpt">{{ cardExcerpt(card.descriptions) }}</p>
        <p v-if="card.completed.length === 1 && card.completed[0]" class="object-note">Выполнено</p>
        <TagNames v-if="card.tags.length" :ids="card.tags" :tags="tags" />
        <p v-if="card.state === 'conflicted'" class="object-note">Есть конфликт. Все варианты доступны при открытии; изменения — после разрешения.</p>
        <button v-if="resolvePlacement && placementConflict(card)" class="resolve-card-placement" data-card-action="resolve" :disabled="!resolvePlacement(card)">Разрешить место</button>
        <button v-if="movable" class="move-card" data-card-action="move" :disabled="readonly || !movableCard(card)">Переместить карточку</button>
        <button v-if="!readonly" data-card-action="lifecycle" :disabled="card.state === 'conflicted'">{{ card.state === 'trashed' ? 'Восстановить' : 'В корзину' }}</button>
      </li>
    </VueDraggable>
  </fieldset>
</template>
