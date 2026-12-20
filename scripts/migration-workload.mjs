import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";

export const id = () => randomBytes(16).toString("hex");

export function summary(samples) {
  assert.ok(samples.length && samples.every(Number.isFinite));
  const sorted = samples.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return { min: sorted[0], median: (sorted[mid] + sorted[sorted.length - 1 - mid]) / 2, max: sorted.at(-1) };
}

export function sampleCard(index) {
  const number = String(index).padStart(5, "0");
  const lines = index % 10 === 0 ? 200 : 20;
  return {
    title: `Карточка ${number} P09 k1`,
    description: Array.from({ length: lines }, (_, line) =>
      `${String(line + 1).padStart(3, "0")} Контрольная заметка P09.01: мысли, задачи и точный исходный текст ${number}.`
    ).join("\n"),
    column: index % 10,
    edits: Math.floor(index / 10) % 5 === 0 ? 10 : 0,
    trash: index % 10 === 9,
  };
}

export async function seedBoard(command, count) {
  const space = id();
  await command("space.create", { space, name: count === 1000 ? "k1" : "small" });
  const columns = Array.from({ length: 10 }, id);
  for (const [i, column] of columns.entries()) {
    await command("column.create", { space, column, name: `Колонка ${i + 1}` });
  }
  for (let i = 0; i < count; i++) {
    const card = id();
    const { column, title, description, edits, trash } = sampleCard(i);
    let current = await command("card.create", { space, card, column: columns[column], title, description });
    for (let edit = 1; edit <= edits; edit++) {
      current = await command("card.edit", { space, card, title: `${title} · ${edit}`, description, expected: current.version });
    }
    if (trash) await command("card.trash", { space, card, expected: current.version });
  }
  return space;
}

export async function verifyBoard(command, space, count) {
  const { columns } = await command("column.list", { space, include_trashed: true });
  assert.equal(columns.length, 10);
  const { cards } = await command("card.list", { space, include_trashed: true });
  assert.equal(cards.length, count);
  const seen = new Set();
  for (const card of cards) {
    const match = /^Карточка (\d{5}) P09 k1/.exec(card.titles[0]);
    assert.ok(match, "Expected a synthetic P09 k1 card");
    const i = Number(match[1]);
    assert.ok(i < count && !seen.has(i));
    seen.add(i);
    const sample = sampleCard(i);
    assert.equal(card.state, sample.trash ? "trashed" : "active");
    assert.deepEqual(card.descriptions, [sample.description]);
    assert.deepEqual(card.titles, [sample.edits ? `${sample.title} · ${sample.edits}` : sample.title]);
    if (i === 0) {
      const history = await command("card.history", { space, card: card.card, after: null, limit: 100, expected: null });
      assert.equal(history.versions.length, 11);
    }
  }
}
