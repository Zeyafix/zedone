use crate::{StorageError, StorageResult, WriteContext, document::put_fresh_scalar};
use automerge::{Automerge, ObjId, ReadDoc, ScalarValue, transaction::Transactable};
use zedone_core::{
    command::CommandResult,
    ordering::{CardPlacement, OrderStore, Rank, RankPart},
    spaces::{SpaceState, SpaceStore},
};

pub(crate) fn decode_rank(value: automerge::Value<'_>) -> StorageResult<Rank> {
    let rank = if let Some(n) = value.as_u64() {
        Rank::Legacy(n)
    } else {
        serde_json::from_str(value.as_str().ok_or(StorageError::InvalidDatabase)?)
            .map_err(|_| StorageError::InvalidDatabase)?
    };
    if !rank.valid() {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(rank)
}
pub(crate) fn ranks(graph: &Automerge, object: &ObjId) -> StorageResult<Vec<Rank>> {
    let mut ranks = graph
        .get_all(object, "position")?
        .into_iter()
        .map(|(v, _)| decode_rank(v))
        .collect::<StorageResult<Vec<_>>>()?;
    if ranks.is_empty() {
        return Err(StorageError::InvalidDatabase);
    }
    ranks.sort_by_key(|r| r.key(""));
    ranks.dedup();
    Ok(ranks)
}
pub(crate) fn decode_place(value: &str) -> StorageResult<CardPlacement> {
    let place: CardPlacement =
        serde_json::from_str(value).map_err(|_| StorageError::InvalidDatabase)?;
    if !crate::columns::valid_id(&place.column) || !place.rank.valid() {
        return Err(StorageError::InvalidDatabase);
    }
    Ok(place)
}
pub(crate) fn placements(graph: &Automerge, object: &ObjId) -> StorageResult<Vec<CardPlacement>> {
    let mut places = graph
        .get_all(object, "placement")?
        .into_iter()
        .map(|(v, _)| decode_place(v.as_str().ok_or(StorageError::InvalidDatabase)?))
        .collect::<StorageResult<Vec<_>>>()?;
    places.sort_by(|a, b| {
        a.column
            .cmp(&b.column)
            .then(a.rank.key("").cmp(&b.rank.key("")))
    });
    places.dedup();
    Ok(places)
}
pub(crate) fn append(items: impl Iterator<Item = (String, Rank)>, id: &str) -> StorageResult<Rank> {
    let items: Vec<_> = items.collect();
    if items.iter().all(|(_, r)| matches!(r, Rank::Legacy(_))) {
        let max = items
            .iter()
            .filter_map(|(_, r)| {
                if let Rank::Legacy(n) = r {
                    Some(*n)
                } else {
                    None
                }
            })
            .max();
        if let Some(n) = max.map_or(Some(0), |n| n.checked_add(1)) {
            return Ok(Rank::Legacy(n));
        }
    }
    let last = items.into_iter().map(|(id, r)| r.key(&id)).max();
    Ok(Rank::between(last.as_deref(), None, id)?)
}
fn rank_scalar(rank: &Rank) -> StorageResult<ScalarValue> {
    Ok(match rank {
        Rank::Legacy(n) => ScalarValue::Uint(*n),
        Rank::Path(_) => ScalarValue::from(
            serde_json::to_string(rank).map_err(|_| StorageError::InvalidDatabase)?,
        ),
    })
}
pub(crate) fn put_rank(
    doc: &mut automerge::transaction::Transaction<'_>,
    object: &ObjId,
    rank: &Rank,
) -> StorageResult<()> {
    doc.put(object, "position", rank_scalar(rank)?)?;
    Ok(())
}
impl OrderStore for WriteContext<'_> {
    fn place_card(&mut self, space: &str, card: &str, place: &CardPlacement) -> CommandResult<()> {
        let object = crate::cards::object(self.read().space(space)?.0, card)?;
        let encoded = serde_json::to_string(place).map_err(|_| StorageError::InvalidDatabase)?;
        Ok(self.edit(space, |doc| {
            doc.put(&object, "placement", encoded)?;
            Ok(())
        })?)
    }
    fn place_column(&mut self, space: &str, column: &str, rank: &Rank) -> CommandResult<()> {
        let object = crate::columns::object(self.read().space(space)?.0, column)?;
        Ok(self.edit(space, |doc| put_rank(doc, &object, rank))?)
    }
    fn column_card_ranks(
        &mut self,
        space: &str,
        column: &str,
    ) -> CommandResult<Vec<(String, Rank)>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(crate::cards::column_active_card_ranks(
            graph, index, space, column,
        )?)
    }
    fn column_last_card_rank(
        &mut self,
        space: &str,
        column: &str,
    ) -> CommandResult<Option<Vec<RankPart>>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        Ok(crate::cards::column_last_rank(graph, index, column)?)
    }
    fn column_ranks(&mut self, space: &str) -> CommandResult<Vec<(String, Rank)>> {
        self.space_state(space)?;
        let (graph, index) = self.read().space(space)?;
        let summaries = crate::columns::summaries(graph, index, space)?;
        let mut items = Vec::new();
        for c in summaries {
            if c.positions.len() == 1
                && c.deletion_groups.is_empty()
                && c.state != SpaceState::Trashed
            {
                items.push((c.column, c.positions.into_iter().next().unwrap()));
            }
        }
        Ok(items)
    }
}
impl zedone_core::column_positions::ColumnPositionStore for WriteContext<'_> {
    fn resolve_column_position(
        &mut self,
        space: &str,
        column: &str,
        position: &Rank,
    ) -> CommandResult<()> {
        let object = crate::columns::object(self.read().space(space)?.0, column)?;
        let value = rank_scalar(position)?;
        Ok(self.edit(space, |doc| {
            put_fresh_scalar(doc, &object, "position", value)
        })?)
    }
}
impl zedone_core::placements::PlacementStore for WriteContext<'_> {
    fn resolve_card_placement(
        &mut self,
        space: &str,
        card: &str,
        place: &CardPlacement,
    ) -> CommandResult<()> {
        let object = crate::cards::object(self.read().space(space)?.0, card)?;
        let encoded = serde_json::to_string(place).map_err(|_| StorageError::InvalidDatabase)?;
        Ok(self.edit(space, |doc| {
            put_fresh_scalar(doc, &object, "placement", encoded)
        })?)
    }
}
