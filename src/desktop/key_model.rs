//! Column selection uses source indices, never positions in a filtered list.
//! Sample equivalence is captured before clipping any values for display.

use reconcile::Row;

pub(super) const SAMPLES: usize = u8::BITS as usize;

#[derive(Debug, Default)]
pub(super) struct SampleKeys {
    rows: usize,
    // One byte per cell: bit i means that sample i has the same exact value.
    // Zero denotes a missing or whitespace-only field, including a short row.
    peers: Vec<[u8; SAMPLES]>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SampleCheck {
    pub rows: usize,
    pub groups: usize,
    pub repeated: u8,
    pub blank: u8,
}

impl SampleKeys {
    pub fn new(rows: &[Row], width: usize) -> Self {
        let n = rows.len().min(SAMPLES);
        let mut peers = vec![[0; SAMPLES]; width];
        for (column, masks) in peers.iter_mut().enumerate() {
            for (i, row) in rows[..n].iter().enumerate() {
                let Some(value) = row.values.get(column) else {
                    continue;
                };
                if value.trim().is_empty() {
                    continue;
                }
                masks[i] |= 1 << i;
                for (j, prior) in rows[..i].iter().enumerate() {
                    if prior.values.get(column) == Some(value) {
                        masks[i] |= 1 << j;
                        masks[j] |= 1 << i;
                    }
                }
            }
        }
        Self { rows: n, peers }
    }

    pub fn blank(&self, column: usize, row: usize) -> bool {
        row < self.rows && self.peers[column][row] == 0
    }

    pub fn check(&self, columns: impl IntoIterator<Item = usize>) -> SampleCheck {
        let mut common = [u8::MAX; SAMPLES];
        let mut any = false;
        for column in columns {
            any = true;
            for (mask, field) in common.iter_mut().zip(self.peers[column]) {
                *mask &= field;
            }
        }
        let mut check = SampleCheck {
            rows: self.rows,
            ..Default::default()
        };
        if any {
            for (row, mask) in common[..self.rows].iter().enumerate() {
                if *mask == 0 {
                    check.blank |= 1 << row;
                } else if mask.count_ones() > 1 {
                    // Each nonblank row always matches itself. Count the first
                    // occurrence once, even when three or more records agree.
                    check.groups += usize::from(mask.trailing_zeros() as usize == row);
                    check.repeated |= mask;
                }
            }
        }
        check
    }
}

impl SampleCheck {
    pub fn next_issue(self, current: usize) -> Option<usize> {
        let all = self.blank | self.repeated;
        (1..=SAMPLES)
            .map(|step| (current + step) % SAMPLES)
            .find(|&row| all & (1 << row) != 0)
    }
}

#[derive(Default)]
pub(super) struct KeyOrder {
    selected: Vec<usize>,
    // One-based positions let the list paint only its visible rows, even if
    // thousands of columns have been selected.
    ranks: Vec<usize>,
    pub cursor: usize,
}

impl KeyOrder {
    pub fn reset(&mut self, width: usize) {
        self.selected.clear();
        self.ranks.clear();
        self.ranks.resize(width, 0);
        self.cursor = 0;
    }

    pub fn indices(&self) -> &[usize] {
        &self.selected
    }

    pub fn rank(&self, column: usize) -> Option<usize> {
        self.ranks.get(column).copied().filter(|&n| n > 0)
    }

    pub fn toggle(&mut self, column: usize) {
        if column >= self.ranks.len() {
            return;
        }
        if let Some(rank) = self.rank(column) {
            self.selected.remove(rank - 1);
            self.ranks[column] = 0;
            for (position, &other) in self.selected.iter().enumerate().skip(rank - 1) {
                self.ranks[other] = position + 1;
            }
            self.cursor = (rank - 1).min(self.selected.len().saturating_sub(1));
        } else {
            self.cursor = self.selected.len();
            self.selected.push(column);
            self.ranks[column] = self.selected.len();
        }
    }

    pub fn shift(&mut self, position: usize, down: bool) {
        let next = if down {
            position.saturating_add(1)
        } else {
            position.saturating_sub(1)
        };
        if position >= self.selected.len() || next >= self.selected.len() {
            return;
        }
        self.ranks
            .swap(self.selected[position], self.selected[next]);
        self.selected.swap(position, next);
        self.cursor = next;
    }
}

#[derive(Default)]
pub(super) struct ColumnFilter {
    pub visible: Vec<usize>,
    pub cursor: usize,
    term: String,
    last_match: usize,
}

impl ColumnFilter {
    pub fn new(n: usize) -> Self {
        Self {
            visible: (0..n).collect(),
            ..Default::default()
        }
    }

    pub fn update(&mut self, headers: &[String], input: &str) -> bool {
        self.update_names(headers, input, |_, _| false)
    }

    pub fn update_names(
        &mut self,
        headers: &[String],
        input: &str,
        alias_matches: impl Fn(usize, &str) -> bool,
    ) -> bool {
        if self.term == input {
            return false;
        }
        self.term.clear();
        self.term.push_str(input);
        if let Some(index) = self.current() {
            self.last_match = index;
        }
        let query = input.to_lowercase();
        self.visible.clear();
        self.visible
            .extend(headers.iter().enumerate().filter_map(|(i, name)| {
                (query.is_empty()
                    || name.to_lowercase().contains(&query)
                    || alias_matches(i, &query))
                .then_some(i)
            }));
        self.cursor = self.visible.binary_search(&self.last_match).unwrap_or(0);
        true
    }

    pub fn current(&self) -> Option<usize> {
        self.visible.get(self.cursor).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_keys_remain_ordered_while_searching_22_reordered_columns() {
        let mut headers: Vec<_> = (0..22).map(|i| format!("field_{i}")).collect();
        let mut order = KeyOrder::default();
        order.reset(headers.len());
        for (i, label) in [
            (0, "store"),
            (6, "day"),
            (1, "region"),
            (13, "batch"),
            (18, "slot"),
        ] {
            headers[i] = label.into();
            order.toggle(i);
        }
        let mut filter = ColumnFilter::new(headers.len());
        filter.update(&headers, "SLo");
        assert_eq!(filter.visible, [18]);
        order.shift(order.rank(filter.current().unwrap()).unwrap() - 1, false);
        assert_eq!(order.indices(), &[0, 6, 1, 18, 13]);
        assert_eq!(order.rank(18), Some(4));
        order.shift(order.cursor, true);
        filter.update(&headers, "");
        assert_eq!(filter.current(), Some(18));
        assert_eq!(order.indices(), &[0, 6, 1, 13, 18]);
        order.shift(0, false);
        order.shift(4, true);
        assert_eq!(order.indices(), &[0, 6, 1, 13, 18]);
        order.toggle(6);
        assert_eq!(order.rank(6), None);
        assert_eq!(order.rank(18), Some(4));
        assert_eq!(order.indices(), &[0, 1, 13, 18]);
    }

    #[test]
    fn filters_wide_unicode_tables_without_changing_source_indices() {
        let mut headers: Vec<_> = (0..16_384).map(|n| format!("字段{n}")).collect();
        headers[16_383] = format!("{}🚉订单", "x".repeat(512));
        let mut filter = ColumnFilter::new(headers.len());
        assert!(filter.update(&headers, "不存在"));
        assert_eq!(filter.current(), None);
        assert!(filter.update(&headers, "🚉订单"));
        assert!(!filter.update(&headers, "🚉订单"));
        assert_eq!(filter.current(), Some(16_383));
        filter.update(&headers, "");
        assert_eq!(filter.cursor, 16_383);
        filter.update(&headers, "missing");
        filter.update(&headers, "missing2");
        filter.update(&headers, "");
        assert_eq!(filter.cursor, 16_383);
    }

    #[test]
    fn sample_groups_use_complete_fields_and_distinguish_missing_or_blank_keys() {
        let p = "x".repeat(4096);
        let records = [
            vec![format!("{p}1"), "01".into()],
            vec![format!("{p}2"), "01".into()],
            vec![format!("{p}1"), "01".into()],
            vec![format!("{p}1"), "01".into()],
            vec![format!("{p}1"), "1".into()],
            vec![format!("{p}1")],
            vec!["　 ".into(), "1".into()],
            vec!["\t".into(), "1".into()],
            vec![format!("{p}2"), "01".into()],
        ];
        let rows: Vec<_> = records
            .into_iter()
            .enumerate()
            .map(|(i, values)| Row {
                record: i as u64 + 2,
                values,
            })
            .collect();
        let data = SampleKeys::new(&rows, 2);
        let result = data.check([0, 1]);
        assert_eq!(
            result,
            SampleCheck {
                rows: 8,
                groups: 1,
                repeated: 0b0000_1101,
                blank: 0b1110_0000
            }
        );
        assert_eq!(result, data.check([1, 0]));
        assert_eq!(result.next_issue(0), Some(2));
        assert_eq!(result.next_issue(7), Some(0));
        assert_eq!(data.check([]).next_issue(0), None);
        assert_eq!(SampleKeys::new(&[], 2).check([0]), SampleCheck::default());
    }
}
