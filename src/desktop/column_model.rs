//! A scope draft owns indices, not a second set of source values. Both sides
//! must be accounted for before any rule can reach the comparison worker.
use reconcile::{ColumnPair, ColumnRules, ResolvedColumns, resolve_columns};
use std::collections::HashMap;

pub(super) type Headers<'a> = [&'a [String]; 2];

/// A validated projection. The original previews remain intact for editing.
pub(super) struct Projection {
    pub rules: ColumnRules,
    pub names: Vec<String>,
    pub aliases: HashMap<usize, String>,
    pub columns: ResolvedColumns,
}

impl Projection {
    pub fn resolve(
        [left, right]: Headers<'_>,
        keys: &[String],
        rules: ColumnRules,
    ) -> Result<Option<Self>, String> {
        let columns = resolve_columns(left, right, keys, &rules).map_err(|err| err.to_string())?;
        if rules.is_empty() {
            return Ok(None);
        }
        let names: Vec<_> = columns.left.iter().map(|&i| left[i].clone()).collect();
        let aliases = columns
            .right
            .iter()
            .enumerate()
            .filter(|&(i, &j)| names[i] != right[j])
            .map(|(i, &j)| (i, right[j].clone()))
            .collect();
        Ok(Some(Self {
            rules,
            names,
            aliases,
            columns,
        }))
    }

    pub fn reverse_rules(&self) -> ColumnRules {
        ColumnRules {
            mappings: self
                .rules
                .mappings
                .iter()
                .map(|p| ColumnPair {
                    left: p.right.clone(),
                    right: p.left.clone(),
                })
                .collect(),
            ignored_left: self.rules.ignored_right.clone(),
            ignored_right: self.rules.ignored_left.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Field {
    pub side: usize,
    pub index: usize,
}

impl Field {
    pub fn other(self, index: usize) -> Self {
        Self {
            side: 1 - self.side,
            index,
        }
    }

    pub fn name(self, tables: Headers<'_>) -> &str {
        &tables[self.side][self.index]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Pending,
    Paired(usize),
    Excluded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Category {
    Pending,
    Keys,
    Pairs,
    Excluded,
}

struct Change {
    first: (Field, Link),
    second: Option<(Field, Link)>,
}

pub(super) struct Draft {
    links: [Vec<Link>; 2],
    // Keys follow A when a paired field is deliberately disconnected.
    ranks: Vec<Option<usize>>,
    history: Vec<Change>,
    pub pending: [usize; 2],
    pub excluded: [usize; 2],
    pub pairs: usize,
    pub key_count: usize,
}

impl Draft {
    pub fn new(tables: Headers<'_>, projection: Option<&Projection>, keys: &[String]) -> Self {
        let [left, right] = tables;
        let mut links = tables.map(|names| vec![Link::Pending; names.len()]);
        if let Some(Projection { columns, .. }) = projection {
            links.iter_mut().for_each(|side| side.fill(Link::Excluded));
            for (&i, &j) in columns.left.iter().zip(&columns.right) {
                links[0][i] = Link::Paired(j);
                links[1][j] = Link::Paired(i);
            }
        } else {
            let positions: HashMap<_, _> = right.iter().enumerate().map(|(i, h)| (h, i)).collect();
            for (i, name) in left.iter().enumerate() {
                if let Some(&j) = positions.get(name) {
                    links[0][i] = Link::Paired(j);
                    links[1][j] = Link::Paired(i);
                }
            }
        }
        let order: HashMap<_, _> = keys.iter().enumerate().map(|(i, h)| (h, i + 1)).collect();
        let mut draft = Self {
            links,
            ranks: left.iter().map(|name| order.get(name).copied()).collect(),
            history: Vec::new(),
            pending: [0; 2],
            excluded: [0; 2],
            pairs: 0,
            key_count: keys.len(),
        };
        draft.recount();
        draft
    }

    fn recount(&mut self) {
        for (side, links) in self.links.iter().enumerate() {
            self.pending[side] = links.iter().filter(|&&s| s == Link::Pending).count();
            self.excluded[side] = links.iter().filter(|&&s| s == Link::Excluded).count();
        }
        self.pairs = self.links[0].len() - self.excluded[0] - self.pending[0];
    }

    pub fn valid(&self) -> bool {
        self.pairs != 0 && self.pending == [0, 0]
    }

    pub fn link(&self, field: Field) -> Link {
        self.links[field.side][field.index]
    }

    pub fn partner(&self, field: Field) -> Option<Field> {
        match self.link(field) {
            Link::Paired(index) => Some(field.other(index)),
            _ => None,
        }
    }

    pub fn key(&self, field: Field) -> Option<usize> {
        let left = if field.side == 0 {
            field
        } else {
            self.partner(field)?
        };
        self.ranks[left.index]
    }

    pub fn filter(
        &self,
        tables: Headers<'_>,
        category: Category,
        origin: Option<Field>,
        search: &str,
        out: &mut Vec<Field>,
    ) {
        let term = search.trim().to_lowercase();
        let matches = |f: Field| term.is_empty() || f.name(tables).to_lowercase().contains(&term);
        out.clear();
        for (side, links) in self.links.iter().enumerate() {
            if origin.is_some_and(|field| field.side == side) {
                continue;
            }
            for (index, &link) in links.iter().enumerate() {
                let item = Field { side, index };
                let visible = match (category, link) {
                    (Category::Pending, Link::Pending) | (Category::Excluded, Link::Excluded) => {
                        matches(item)
                    }
                    (Category::Pairs | Category::Keys, Link::Paired(j)) if side == 0 => {
                        (category != Category::Keys || self.ranks[index].is_some())
                            && (matches(item) || matches(item.other(j)))
                    }
                    _ => false,
                };
                if visible {
                    out.push(item);
                }
            }
        }
        if category == Category::Keys {
            out.sort_unstable_by_key(|field| self.ranks[field.index]);
        }
    }

    fn change(&mut self, first: (Field, Link), second: Option<(Field, Link)>) {
        let previous = |(field, _)| (field, self.link(field));
        self.history.push(Change {
            first: previous(first),
            second: second.map(previous),
        });
        for (field, link) in [Some(first), second].into_iter().flatten() {
            self.links[field.side][field.index] = link;
        }
        self.recount();
    }

    pub fn pair(&mut self, a: Field, b: Field) {
        if a.side != b.side && self.link(a) == Link::Pending && self.link(b) == Link::Pending {
            self.change((a, Link::Paired(b.index)), Some((b, Link::Paired(a.index))));
        }
    }

    pub fn disconnect(&mut self, field: Field) {
        self.change(
            (field, Link::Pending),
            self.partner(field).map(|p| (p, Link::Pending)),
        );
    }

    pub fn exclude(&mut self, field: Field) -> bool {
        if self.key(field).is_some() {
            return false;
        }
        self.change(
            (field, Link::Excluded),
            self.partner(field).map(|p| (p, Link::Excluded)),
        );
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn undo(&mut self) -> Option<Field> {
        let last = self.history.pop()?;
        for (field, before) in [Some(last.first), last.second].into_iter().flatten() {
            self.links[field.side][field.index] = before;
        }
        self.recount();
        Some(last.first.0)
    }

    pub fn rules(&self, tables: Headers<'_>) -> Result<ColumnRules, String> {
        if !self.valid() {
            return Err("请处理所有未配对列，并至少保留一对列。".into());
        }
        let mut rules = ColumnRules::default();
        for (i, &link) in self.links[0].iter().enumerate() {
            let left = &tables[0][i];
            match link {
                Link::Paired(j) if left != &tables[1][j] => rules.mappings.push(ColumnPair {
                    left: left.clone(),
                    right: tables[1][j].clone(),
                }),
                Link::Excluded => rules.ignored_left.push(left.clone()),
                _ => {}
            }
        }
        rules.ignored_right.extend(
            tables[1]
                .iter()
                .zip(&self.links[1])
                .filter(|&(_, link)| *link == Link::Excluded)
                .map(|(name, _)| name.clone()),
        );
        Ok(rules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(index: usize) -> Field {
        Field { side: 0, index }
    }
    fn b(index: usize) -> Field {
        Field { side: 1, index }
    }
    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("字段_{i}")).collect()
    }

    #[test]
    fn keeps_an_extra_column_pending_until_explicitly_excluded() {
        let left = names(41);
        let right = names(40);
        let tables = [left.as_slice(), right.as_slice()];
        let mut draft = Draft::new(tables, None, &[]);
        assert_eq!(draft.pending, [1, 0]);
        assert!(draft.rules(tables).is_err());
        assert!(draft.exclude(a(40)));
        let projection = Projection::resolve(tables, &[], draft.rules(tables).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(projection.names, right);
        assert_eq!(projection.rules.ignored_left, ["字段_40"]);
        assert_eq!(draft.undo(), Some(a(40)));
        assert!(!draft.valid());
        assert!(!draft.can_undo());
    }

    #[test]
    fn recovers_both_sides_and_ordered_keys_when_swapped() {
        let left = names(50);
        let mut right = names(50);
        right[3] = "新键".into();
        right.reverse();
        let tables = [left.as_slice(), right.as_slice()];
        let keys = ["字段_3".into(), "字段_2".into()];
        let mut draft = Draft::new(tables, None, &keys);
        assert_eq!(draft.pending, [1, 1]);
        assert_eq!(draft.key(a(3)), Some(1));
        assert!(!draft.exclude(a(3)));
        draft.pair(b(46), a(3));
        assert_eq!(draft.key(b(46)), Some(1));
        assert!(!draft.exclude(b(46)));
        assert!(draft.exclude(a(0)) && draft.exclude(a(5)));
        assert_eq!(draft.excluded, [2, 2]);
        assert_eq!(draft.pairs, 48);
        let plan = Projection::resolve(tables, &keys, draft.rules(tables).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(plan.aliases[&2], "新键");
        let swap = [right.as_slice(), left.as_slice()];
        let new_keys = ["新键".into(), "字段_2".into()];
        let reverse = Projection::resolve(swap, &new_keys, plan.reverse_rules())
            .unwrap()
            .unwrap();
        assert_eq!(reverse.names[reverse.columns.keys[0]], "新键");
        assert_eq!(reverse.rules.ignored_right, ["字段_0", "字段_5"]);
        let restored = Draft::new(tables, Some(&plan), &keys);
        assert_eq!(restored.rules(tables).unwrap(), plan.rules);
    }

    #[test]
    fn unlinks_same_name_pairs_and_rejects_reused_or_unavailable_targets() {
        let names = names(2);
        let tables = [names.as_slice(), names.as_slice()];
        let mut draft = Draft::new(tables, None, &[]);
        draft.disconnect(a(0));
        draft.pair(a(0), b(1));
        draft.pair(b(0), b(0));
        assert_eq!(draft.pending, [1, 1]);
        draft.disconnect(a(1));
        draft.pair(a(0), b(1));
        draft.pair(a(1), b(0));
        let p = Projection::resolve(tables, &[], draft.rules(tables).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(p.columns.right, [1, 0]);
        for _ in 0..4 {
            draft.undo().unwrap();
        }
        assert!(draft.rules(tables).unwrap().is_empty());
        draft.exclude(a(0));
        draft.exclude(a(1));
        assert!(draft.rules(tables).is_err());
        draft.disconnect(b(1));
        assert_eq!(draft.pending, [0, 1]);
    }

    #[test]
    fn rule_keys_follow_the_composite_key_order_and_search_both_names() {
        let left = names(16_384);
        let mut right = left.clone();
        right[16383] = "结算行号".into();
        let headers = [left.as_slice(), right.as_slice()];
        let keys = [left[16383].clone(), left[3].clone(), left[0].clone()];
        let mut draft = Draft::new(headers, None, &keys);
        draft.pair(a(16383), b(16383));
        let mut rows = Vec::new();
        draft.filter(headers, Category::Keys, None, "", &mut rows);
        assert_eq!(rows, [a(16383), a(3), a(0)]);
        assert_eq!(draft.key_count, 3);
        draft.filter(headers, Category::Keys, None, "结算", &mut rows);
        assert_eq!(rows, [a(16383)]);
        draft.filter(headers, Category::Keys, None, "字段_1", &mut rows);
        assert_eq!(rows, [a(16383)]);
        assert_eq!(draft.key(rows[0]), Some(1));
    }

    #[test]
    fn both_names_are_searchable_in_a_wide_draft_and_the_picker_only_offers_unpaired_columns() {
        let left = names(16_384);
        let mut right = names(16_384);
        right[16383] = "结算Amt".into();
        let tables = [left.as_slice(), right.as_slice()];
        let mut draft = Draft::new(tables, None, &[]);
        let mut rows = vec![];
        draft.filter(tables, Category::Pending, Some(a(16383)), "aMT", &mut rows);
        assert_eq!(rows, [b(16383)]);
        draft.pair(a(16383), b(16383));
        for term in ["结算AMT", "字段_16383"] {
            draft.filter(tables, Category::Pairs, None, term, &mut rows);
            assert_eq!(rows, [a(16383)]);
        }
        draft.filter(tables, Category::Pending, None, "", &mut rows);
        assert!(rows.is_empty());
        draft.exclude(a(16383));
        draft.filter(tables, Category::Excluded, None, "", &mut rows);
        assert_eq!(rows, [a(16383), b(16383)]);
    }
}
