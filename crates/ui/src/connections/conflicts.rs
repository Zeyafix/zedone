use super::*;
use zedone_core::{
    cards::{ResolveCardDeletion, ResolveCardText, SetCardCompleted},
    cleanup::{InspectTrash, ResolvePurge, TrashSelection},
    column_positions::{InspectColumnPositions, ResolveColumnPosition},
    columns::{ResolveColumnDeletion, ResolveColumnName},
    ordering::{CardPlacement, Rank},
    placements::{InspectCardPlacements, ResolveCardPlacement},
    replay::StateVersion,
    spaces::{ReadSpace, ResolveSpaceDeletion, ResolveSpaceName, SpaceContents, SpaceState},
    tag_assignments::{InspectCardTags, ResolveCardTag},
    tag_deletion::ResolveTagDeletion,
    tag_names::{ResolveTagNames, TagNameChoice},
    tags::TagSnapshot,
};

#[derive(Clone)]
pub(super) enum ConflictAction {
    Spaces,
    Open(String),
    Resolve(Target, Choice),
    Text(Target, String, String),
    TextTag(Vec<TagSnapshot>, usize),
    Names(Vec<TagSnapshot>),
    SaveNames(Vec<TagSnapshot>),
}
impl From<ConflictAction> for Action {
    fn from(a: ConflictAction) -> Self {
        Self::Conflict(a)
    }
}

#[derive(Clone)]
pub(super) struct Target {
    space: String,
    id: String,
    expected: StateVersion,
}

#[derive(Clone)]
pub(super) enum Choice {
    SpaceName(String),
    ColumnName(String),
    Space(bool),
    Column(bool),
    Card(bool),
    Tag(bool),
    Purge(TrashSelection, bool),
    Position(Rank),
    Placement(CardPlacement),
    Completed(bool),
    Assignment(String, StateVersion, bool),
}

fn purged(groups: &[String]) -> bool {
    groups.iter().any(|v| v == "purged")
}
fn before(id: Option<String>, lookup: impl FnOnce(&str) -> Option<String>) -> String {
    match id {
        None => "в конец".into(),
        Some(id) => format!("перед «{}»", lookup(&id).unwrap_or(id)),
    }
}

impl Page {
    fn resolution(&mut self, label: &str, context: &str, t: &Target, c: Choice) {
        self.confirm(
            label,
            format!("{context}\n{label}?"),
            ConflictAction::Resolve(t.clone(), c),
        );
    }
    fn deletion(&mut self, label: &str, t: &Target, choice: fn(bool) -> Choice) {
        self.note(format!("Удаление · {label}"));
        self.resolution("Сохранить объект", label, t, choice(true));
        self.resolution("Подтвердить удаление", label, t, choice(false));
    }
    fn names(&mut self, kind: &str, names: &[String], t: &Target, choice: fn(String) -> Choice) {
        if names.len() < 2 {
            return;
        }
        self.note(format!("{kind} · разные названия"));
        for name in names {
            self.resolution(&format!("Оставить «{name}»"), kind, t, choice(name.clone()))
        }
    }
}

impl NativeSession {
    async fn purge_choices(
        &self,
        p: &mut Page,
        label: &str,
        space: &str,
        selection: TrashSelection,
    ) -> Result<()> {
        let preview = self
            .command(InspectTrash {
                space: space.into(),
                selection,
            })
            .await?;
        let target = Target {
            space: space.into(),
            id: space.into(),
            expected: preview.version,
        };
        let context = format!(
            "Очистка · {label}\nКолонок — {}, карточек — {}",
            preview.columns.len(),
            preview.cards.len()
        );
        p.note(context.clone());
        p.resolution(
            "Восстановить",
            &context,
            &target,
            Choice::Purge(preview.selection.clone(), true),
        );
        p.resolution(
            "Удалить окончательно",
            &context,
            &target,
            Choice::Purge(preview.selection, false),
        );
        Ok(())
    }
    async fn conflicts(&mut self, space: String) -> Result<()> {
        let snapshot = self
            .command(ReadSpace {
                space: space.clone(),
                include_column_contents: Some(false),
            })
            .await?;
        let t = Target {
            space: space.clone(),
            id: space.clone(),
            expected: snapshot.version,
        };
        let mut p = Page::new("Конфликты");
        let name = snapshot.names.join(" / ");
        p.note(name.clone());
        p.button("Обновить конфликты", ConflictAction::Open(space.clone()));
        let initial = p.count();
        if purged(&snapshot.deletion_groups) {
            self.purge_choices(&mut p, &name, &space, TrashSelection::Space)
                .await?;
        } else if snapshot.state == SpaceState::Conflicted {
            p.deletion(&format!("Пространство «{name}»"), &t, Choice::Space);
        } else if snapshot.state == SpaceState::Active {
            p.names("Пространство", &snapshot.names, &t, Choice::SpaceName);
            if let Some(contents) = snapshot.contents {
                self.column_conflicts(&mut p, &contents).await?;
                self.card_conflicts(&mut p, &contents).await?;
                tag_conflicts(&mut p, &contents);
            }
        }
        if p.count() == initial {
            p.note("Нет нерешённых конфликтов")
        }
        p.button("Другие пространства", ConflictAction::Spaces);
        self.show_page(p);
        Ok(())
    }

    async fn column_conflicts(&self, p: &mut Page, contents: &SpaceContents) -> Result<()> {
        for col in &contents.columns {
            let target = Target {
                space: col.space.clone(),
                id: col.column.clone(),
                expected: col.version,
            };
            let name = format!("Колонка «{}»", col.names.join(" / "));
            if purged(&col.deletion_groups) {
                self.purge_choices(
                    p,
                    &name,
                    &col.space,
                    TrashSelection::Objects {
                        columns: vec![col.column.clone()],
                        cards: vec![],
                    },
                )
                .await?;
            } else if col.state == SpaceState::Conflicted {
                p.deletion(&name, &target, Choice::Column);
            } else if col.state == SpaceState::Active {
                p.names("Колонка", &col.names, &target, Choice::ColumnName);
                if col.positions.len() > 1 {
                    let positions = self
                        .command(InspectColumnPositions {
                            space: col.space.clone(),
                            column: col.column.clone(),
                        })
                        .await?;
                    let target = Target {
                        expected: positions.column.version,
                        ..target
                    };
                    p.note(format!("Порядок · {name}"));
                    for c in positions.choices {
                        let place = before(c.before, |id| column_name(contents, id));
                        p.resolution(
                            &format!("Переместить {place}"),
                            &name,
                            &target,
                            Choice::Position(c.position),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    async fn card_conflicts(&self, p: &mut Page, contents: &SpaceContents) -> Result<()> {
        for card in contents
            .cards
            .iter()
            .filter(|c| c.state == SpaceState::Conflicted)
        {
            let target = Target {
                space: card.space.clone(),
                id: card.card.clone(),
                expected: card.version,
            };
            let name = format!("Карточка «{}»", card.titles.join(" / "));
            if purged(&card.deletion_groups) {
                self.purge_choices(
                    p,
                    &name,
                    &card.space,
                    TrashSelection::Objects {
                        columns: vec![],
                        cards: vec![card.card.clone()],
                    },
                )
                .await?;
                continue;
            }
            if card.deletion_conflict {
                p.deletion(&name, &target, Choice::Card);
                continue;
            }
            if card.titles.len() > 1 || card.descriptions.len() > 1 {
                p.note(format!("Текст · {name}"));
                for t in &card.titles {
                    p.note(format!("Заголовок · {t}"))
                }
                for d in &card.descriptions {
                    p.note(format!("Описание · {d}"))
                }
                p.button(
                    "Объединить текст",
                    ConflictAction::Text(
                        target.clone(),
                        card.titles.join(" / "),
                        card.descriptions.join("\n\n"),
                    ),
                );
            }
            if card.completed.len() > 1 {
                p.note(format!("Выполнение · {name}"));
                p.resolution("Завершить", &name, &target, Choice::Completed(true));
                p.resolution("Вернуть в работу", &name, &target, Choice::Completed(false));
            }
            if card.placements.len() > 1 || card.columns.len() > 1 || card.positions.len() > 1 {
                let placements = self
                    .command(InspectCardPlacements {
                        space: card.space.clone(),
                        card: card.card.clone(),
                    })
                    .await?;
                let t = Target {
                    expected: placements.card.version,
                    ..target.clone()
                };
                p.note(format!("Положение · {name}"));
                for c in placements.choices {
                    let column = column_name(contents, &c.placement.column)
                        .unwrap_or_else(|| c.placement.column.clone());
                    let place = before(c.before, |id| {
                        contents
                            .cards
                            .iter()
                            .find(|c| c.card == id)
                            .map(|c| c.titles.join(" / "))
                    });
                    p.resolution(
                        &format!("В «{column}» {place}"),
                        &name,
                        &t,
                        Choice::Placement(c.placement),
                    );
                }
            }
            if !contents.tags.is_empty() {
                let tags = self
                    .command(InspectCardTags {
                        space: card.space.clone(),
                        card: card.card.clone(),
                    })
                    .await?;
                for a in tags.assignments.iter().filter(|a| a.values.len() > 1) {
                    let Some(tag) = contents.tags.iter().find(|s| s.tag == a.tag) else {
                        continue;
                    };
                    let context = format!("{name} · тег «{}»", tag.names.join(" / "));
                    p.note(context.clone());
                    let t = Target {
                        expected: tags.card.version,
                        ..target.clone()
                    };
                    for present in [true, false] {
                        p.resolution(
                            if present {
                                "Назначить тег"
                            } else {
                                "Снять тег"
                            },
                            &context,
                            &t,
                            Choice::Assignment(tag.tag.clone(), tag.version, present),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) async fn conflict_action(&mut self, a: ConflictAction) -> Result<()> {
        use ConflictAction::*;
        match a {
            Spaces => {
                self.reload_spaces_and_board().await?;
                let mut p = Page::new("Конфликты");
                p.note("Выберите пространство для проверки.");
                for s in &self.engine.spaces {
                    if s.state != SpaceState::Trashed {
                        p.button(s.names.join(" / "), Open(s.id.clone()))
                    }
                }
                self.show_page(p);
            }
            Open(space) => self.conflicts(space).await?,
            Resolve(target, choice) => {
                self.resolve_choice(target.clone(), choice).await?;
                self.after_resolution(target.space).await?;
            }
            Text(t, title, description) => self.prompt(
                Input::Text(Text(t, String::new(), String::new())),
                "Объединить текст",
                "Заголовок",
                title,
                Some(("Описание", description)),
                "Сохранить",
            ),
            Names(group) => {
                let mut p = Page::new("Названия тегов");
                for (i, s) in group.iter().enumerate() {
                    p.button(
                        format!("Тег {} · {}", i + 1, s.names.join(" / ")),
                        ConflictAction::TextTag(group.clone(), i),
                    );
                }
                if group.iter().all(|s| s.names.len() == 1) {
                    p.confirm(
                        "Сохранить названия",
                        group
                            .iter()
                            .map(|s| s.names[0].clone())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        SaveNames(group),
                    )
                }
                p.button("Отмена", Action::Cancel);
                self.show_page(p);
            }
            TextTag(group, i) => {
                let name = group[i].names.join(" / ");
                self.prompt(
                    Input::Tag(TextTag(group, i)),
                    "Название тега",
                    "Новое название",
                    name,
                    None,
                    "Применить",
                );
            }
            SaveNames(group) => {
                let first = group.first().ok_or_else(invalid)?;
                let space = first.space.clone();
                let tag = first.tag.clone();
                let names = group
                    .into_iter()
                    .map(|t| TagNameChoice {
                        tag: t.tag,
                        name: t.names[0].clone(),
                        expected: t.version,
                    })
                    .collect();
                self.command(ResolveTagNames {
                    space: space.clone(),
                    tag,
                    names,
                })
                .await?;
                self.after_resolution(space).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn submit_conflict(
        &mut self,
        action: ConflictAction,
        title: String,
        description: String,
    ) -> Result<()> {
        match action {
            ConflictAction::Text(t, _, _) => {
                self.command(ResolveCardText {
                    space: t.space.clone(),
                    card: t.id,
                    title,
                    description,
                    expected: t.expected,
                })
                .await?;
                self.after_resolution(t.space).await
            }
            ConflictAction::TextTag(mut group, i) => {
                group[i].names = vec![title];
                self.conflict_action(ConflictAction::Names(group)).await
            }
            _ => Err(invalid()),
        }
    }
    async fn after_resolution(&mut self, space: String) -> Result<()> {
        self.reload_spaces_and_board().await?;
        if self
            .engine
            .spaces
            .iter()
            .any(|s| s.id == space && s.state != SpaceState::Trashed)
        {
            self.conflicts(space).await?;
        } else {
            self.hub()
        }
        self.engine.set_status("Решение сохранено");
        Ok(())
    }

    async fn resolve_choice(&self, t: Target, choice: Choice) -> Result<()> {
        let Target {
            space,
            id,
            expected,
        } = t;
        match choice {
            Choice::SpaceName(name) => {
                self.command(ResolveSpaceName {
                    space,
                    name,
                    expected,
                })
                .await?;
            }
            Choice::ColumnName(name) => {
                self.command(ResolveColumnName {
                    space,
                    column: id,
                    name,
                    expected,
                })
                .await?;
            }
            Choice::Space(keep) => {
                self.command(ResolveSpaceDeletion {
                    space,
                    expected,
                    keep,
                })
                .await?;
            }
            Choice::Column(keep) => {
                self.command(ResolveColumnDeletion {
                    space,
                    column: id,
                    expected,
                    keep,
                })
                .await?;
            }
            Choice::Card(keep) => {
                self.command(ResolveCardDeletion {
                    space,
                    card: id,
                    expected,
                    keep,
                })
                .await?;
            }
            Choice::Tag(keep) => {
                self.command(ResolveTagDeletion {
                    space,
                    tag: id,
                    expected,
                    keep,
                })
                .await?;
            }
            Choice::Purge(selection, keep) => {
                self.command(ResolvePurge {
                    space,
                    selection,
                    keep,
                    expected,
                })
                .await?;
            }
            Choice::Position(position) => {
                self.command(ResolveColumnPosition {
                    space,
                    column: id,
                    position,
                    expected,
                })
                .await?;
            }
            Choice::Placement(placement) => {
                self.command(ResolveCardPlacement {
                    space,
                    card: id,
                    placement,
                    expected,
                })
                .await?;
            }
            Choice::Completed(completed) => {
                self.command(SetCardCompleted {
                    space,
                    card: id,
                    completed,
                    expected,
                })
                .await?;
            }
            Choice::Assignment(tag, expected_tag, present) => {
                self.command(ResolveCardTag {
                    space,
                    card: id,
                    tag,
                    expected_tag,
                    present,
                    expected,
                })
                .await?;
            }
        }
        Ok(())
    }
}

fn column_name(contents: &SpaceContents, id: &str) -> Option<String> {
    contents
        .columns
        .iter()
        .find(|c| c.column == id)
        .map(|c| c.names.join(" / "))
}

fn tag_conflicts(p: &mut Page, contents: &SpaceContents) {
    let mut seen = std::collections::BTreeSet::new();
    for s in &contents.tags {
        let t = Target {
            space: s.space.clone(),
            id: s.tag.clone(),
            expected: s.version,
        };
        if s.deletion_conflict {
            p.deletion(&format!("Тег «{}»", s.names.join(" / ")), &t, Choice::Tag);
        } else if !s.name_group.is_empty() && !seen.contains(&s.tag) {
            seen.extend(s.name_group.iter().cloned());
            let group: Vec<_> = contents
                .tags
                .iter()
                .filter(|v| s.name_group.contains(&v.tag))
                .cloned()
                .collect();
            p.note(format!(
                "Теги · {}",
                group
                    .iter()
                    .flat_map(|s| s.names.clone())
                    .collect::<Vec<_>>()
                    .join(" / ")
            ));
            p.button("Разрешить названия тегов", ConflictAction::Names(group));
        }
    }
}
