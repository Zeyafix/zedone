use super::{Admin, Page};
use std::sync::OnceLock;

const NOTICES: &str = include_str!("../../../../../packaging/legal/THIRD_PARTY_NOTICES.txt");
const GROUP: usize = 20;
const PAGE: usize = 48;

#[derive(Clone, Copy)]
pub(in crate::panels) enum Document {
    License,
    Terms,
    Services,
    Component(usize),
}

fn index() -> &'static [usize] {
    static INDEX: OnceLock<Vec<usize>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut pos = 0;
        let mut entries = Vec::new();
        for line in NOTICES.split_inclusive('\n') {
            if ["cargo:", "npm:", "maven:"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
            {
                entries.push(pos);
            }
            pos += line.len();
        }
        entries.push(NOTICES.len());
        entries
    })
}

fn component(i: usize) -> &'static str {
    &NOTICES[index()[i]..index()[i + 1]]
}

pub(super) fn components(start: usize) -> Page {
    let mut p = Page::new("Сторонние компоненты");
    let total = index().len() - 1;
    if start == 0 {
        p.note(&NOTICES[..index()[0]]);
    } else {
        p.button("Предыдущие компоненты", Admin::Components(start - GROUP));
    }
    for i in start..(start + GROUP).min(total) {
        p.button(
            component(i).lines().next().unwrap_or_default(),
            Admin::Document(Document::Component(i), 0),
        );
    }
    if start + GROUP < total {
        p.button("Следующие компоненты", Admin::Components(start + GROUP));
    }
    p
}

pub(super) fn document(doc: Document, offset: usize) -> Page {
    let mut p = Page::new("Лицензии и авторство");
    let text = match doc {
        Document::License => {
            p.button(
                "Условия CC BY-NC-SA 4.0",
                Admin::Document(Document::Terms, 0),
            );
            p.button("Сторонние компоненты", Admin::Components(0));
            if cfg!(target_os = "android") {
                p.button("Сервисы Android", Admin::Document(Document::Services, 0));
            }
            include_str!("../../../../../LICENSE")
        }
        Document::Terms => include_str!("../../../../../packaging/legal/CC-BY-NC-SA-4.0.txt"),
        Document::Services => include_str!("../../../../../packaging/legal/ANDROID-SERVICES.txt"),
        Document::Component(i) => {
            p.button("К списку компонентов", Admin::Components(i / GROUP * GROUP));
            component(i)
        }
    };
    if offset > 0 {
        p.button("Предыдущая страница", Admin::Document(doc, offset - PAGE));
    }
    let mut lines = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .skip(offset);
    for line in lines.by_ref().take(PAGE) {
        let mut remaining = line;
        while !remaining.is_empty() {
            let bytes = remaining.floor_char_boundary(512);
            p.note(&remaining[..bytes]);
            remaining = &remaining[bytes..];
        }
    }
    if lines.next().is_some() {
        p.button("Следующая страница", Admin::Document(doc, offset + PAGE));
    }
    p
}

#[test]
fn offline_index_reaches_every_packaged_source() {
    let count = NOTICES
        .lines()
        .filter(|line| line.starts_with("Source: "))
        .count();
    assert!(count > 0);
    assert_eq!(index().len() - 1, count);
    for i in 0..count {
        assert!(component(i).contains("Source: "));
    }
}
