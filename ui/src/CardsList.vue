<script setup lang="ts">
import { computed, shallowRef, watch } from "vue";
import { VueDraggable, type DraggableEvent } from "vue-draggable-plus";
import type { Card } from "./workspace-api";
import TagNames from "./TagNames.vue";
import { cardTitle, dragOptions, movableCard, placementConflict } from "./board-order";

const props = defineProps<{ cards: Card[]; tags: ReadonlyMap<string, string>; blocked: boolean; readonly?: boolean; movable?: boolean; resolvePlacement?: (card: Card) => boolean; column?: string; group?: string; reset?: number }>();
const emit = defineEmits<{
  open: [action: { kind: "card.read" | "card.trash" | "card.restore"; target: Card }, event: Event];
  move: [card: Card, event: Event]; start: [event: DraggableEvent]; end: [event: DraggableEvent];
  resolve: [card: Card, event: Event];
}>();
const presented = shallowRef<Card[]>([]);
watch(() => [props.cards, props.reset], () => { presented.value = [...props.cards]; }, { immediate: true });
const cardsById = computed(() => new Map(presented.value.map(card => [card.card, card])));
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
  <fieldset :disabled="blocked" :aria-busy="blocked || undefined" class="cards-fieldset">
    <VueDraggable v-model="presented" tag="ul" class="cards-list" :class="{ 'movable-cards': movable, 'large-cards': presented.length > 25 }" aria-label="Карточки" :data-column="column"
      v-bind="dragOptions" :group="group" handle=".card-handle" draggable=".card-note" filter=".move-locked" :prevent-on-filter="false"
      :disabled="!movable || blocked || readonly" @click="onListClick" @start="emit('start', $event)" @end="emit('end', $event)">
      <li v-for="card in presented" :key="card.card" v-memo="[card, tags, readonly, movable, resolvePlacement]" class="card-note" :class="{ 'move-locked': !movableCard(card) }" :data-card="card.card">
        <button v-if="movable && movableCard(card)" class="card-handle drag-handle" data-card-action="move" :disabled="readonly" :aria-label="`Переместить: ${cardTitle(card)}`" title="Удерживайте для перетаскивания или нажмите, чтобы выбрать место">⠿</button>
        <button class="card-title" data-card-action="read">{{ card.titles.length === 1 ? card.titles[0] : 'Конфликт заголовков' }}</button>
        <p v-if="card.descriptions.some(text => text.length)" class="card-excerpt">{{ card.descriptions.join('\n\n') }}</p>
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
