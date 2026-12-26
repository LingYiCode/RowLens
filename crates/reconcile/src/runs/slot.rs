//! Sort a chunk by compact offsets. Reuse the lengths from write_packet's
//! in-memory header so caching eight key bytes keeps each slot at 12 bytes.
//! Disk reads separately validate lengths and checksums during the merge.
pub(super) struct Slot {
    start: u32,
    head: [u8; 8],
}

const _: () = assert!(size_of::<Slot>() == 12);

impl Slot {
    pub(super) fn new(start: usize) -> Self {
        // The sort arena is bounded by the 1 GiB buffer limit.
        debug_assert!(u32::try_from(start).is_ok());
        Self {
            start: start as u32,
            head: [0; 8],
        }
    }

    pub(super) fn key<'a>(&self, arena: &'a [u8]) -> &'a [u8] {
        let packet = &arena[self.start as usize..];
        let len = u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize;
        &packet[8..8 + len]
    }

    pub(super) fn bytes<'a>(&self, arena: &'a [u8]) -> &'a [u8] {
        let packet = &arena[self.start as usize..];
        let tag = u32::from_le_bytes(packet[..4].try_into().unwrap()) as usize;
        let cells = u32::from_le_bytes(packet[4..8].try_into().unwrap()) as usize;
        &packet[..8 + tag + cells]
    }

    // Estimate where tags start to differ. An empty first field should not
    // prevent using a shared order-number prefix in the rest of the chunk.
    fn shared<'a>(slots: &[Self], arena: &'a [u8]) -> &'a [u8] {
        let mut sample = slots
            .iter()
            .step_by(slots.len().div_ceil(32).max(1))
            .map(|s| s.key(arena))
            .filter(|tag| !tag.starts_with(&[0; 4]));
        let first = sample.next().unwrap_or_default();
        let mut common = &first[..first.len().min(64)];
        for tag in sample {
            let len = common.iter().zip(tag).take_while(|(a, b)| a == b).count();
            common = &common[..len];
        }
        common
    }

    // Every tag outside the sampled interval falls entirely before or after
    // the interval. Clamp it to that endpoint. Padding and clamping can only
    // create ties, which always compare the complete tags below.
    fn prefix(tag: &[u8], common: &[u8]) -> [u8; 8] {
        let Some(tail) = tag.strip_prefix(common) else {
            return if tag < common { [0; 8] } else { [255; 8] };
        };
        if let Some(head) = tail.first_chunk::<8>() {
            return *head;
        }
        let mut head = [0; 8];
        head[..tail.len()].copy_from_slice(tail);
        head
    }

    fn compare(&self, other: &Self, arena: &[u8]) -> std::cmp::Ordering {
        u64::from_be_bytes(self.head)
            .cmp(&u64::from_be_bytes(other.head))
            .then_with(|| self.key(arena).cmp(other.key(arena)))
    }

    pub(super) fn sort(slots: &mut [Self], arena: &[u8]) {
        if slots.iter().map(|s| s.key(arena)).is_sorted() {
            return;
        }
        if slots.iter().rev().map(|s| s.key(arena)).is_sorted() {
            // Complete tags include side and record, even for duplicate keys.
            slots.reverse();
            return;
        }
        let common = Self::shared(slots, arena);
        for slot in slots.iter_mut() {
            slot.head = Self::prefix(slot.key(arena), common);
        }
        slots.sort_unstable_by(|a, b| a.compare(b, arena));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runs::{Packet, write_packet};

    // Encode independently of the cache, including each column's byte length
    // and the side/record suffix that orders duplicate rows.
    fn tag(fields: &[&str], right: bool, record: u64) -> Vec<u8> {
        let mut tag = Vec::new();
        for field in fields {
            tag.extend_from_slice(&(field.len() as u32).to_be_bytes());
            tag.extend_from_slice(field.as_bytes());
        }
        tag.push(u8::from(right));
        tag.extend_from_slice(&record.to_be_bytes());
        tag
    }

    fn packets(tags: &[Vec<u8>]) -> (Vec<Slot>, Vec<u8>) {
        let mut arena = Vec::new();
        let slots = tags
            .iter()
            .enumerate()
            .map(|(i, tag)| {
                let slot = Slot::new(arena.len());
                let packet = Packet {
                    tag: tag.clone(),
                    cells: vec![i as u8; i % 257 + 3],
                };
                write_packet(&mut arena, &packet).unwrap();
                assert_eq!(slot.key(&arena), tag);
                assert_eq!(slot.bytes(&arena).len(), 8 + tag.len() + packet.cells.len());
                slot
            })
            .collect();
        (slots, arena)
    }

    fn verify(slots: &mut [Slot], arena: &[u8], tags: &[Vec<u8>], common: &[u8]) {
        for slot in slots.iter_mut() {
            slot.head = Slot::prefix(slot.key(arena), common);
        }
        for (i, a) in slots.iter().enumerate() {
            for (j, b) in slots.iter().enumerate() {
                assert_eq!(a.compare(b, arena), tags[i].cmp(&tags[j]), "{i} vs {j}");
            }
        }
    }

    #[test]
    fn every_prefix_and_short_tail_preserve_byte_order_including_extreme_ties() {
        let mut tags = vec![vec![], vec![0; 8], vec![255; 8], vec![255; 9]];
        // A sampled prefix of [127] gives the same head to a clamped
        // outlier and a real in-range tag at either endpoint.
        for edge in [0, 255] {
            let inside = [vec![127], vec![edge; 8]].concat();
            assert_eq!(Slot::prefix(&[edge], &[127]), Slot::prefix(&inside, &[127]));
            tags.push(inside);
        }
        for n in 1..=7 {
            tags.push(vec![0; n]);
            tags.push(vec![255; n]);
        }
        // Exhaust all strings up to three bytes over a small alphabet.
        for n in 0..=3 {
            for mut bits in 0..3_usize.pow(n) {
                tags.push(
                    (0..n)
                        .map(|_| {
                            let b = [0, 127, 255][bits % 3];
                            bits /= 3;
                            b
                        })
                        .collect(),
                );
            }
        }
        let (mut slots, arena) = packets(&tags);
        for common in &tags {
            verify(&mut slots, &arena, &tags, common);
        }
    }

    #[test]
    fn byte_prefix_may_split_utf8_or_cross_fields_without_affecting_duplicate_order() {
        let wide = "单".repeat(25_000);
        let mut tags = Vec::new();
        for first in [
            "",
            "\0",
            "0",
            "00",
            "001",
            "1",
            "单",
            "包",
            "a",
            "a,b",
            "ab",
            "订单-00000001",
            "订单-00000002",
            &wide,
        ] {
            for last in ["", "bc", "c", "b,c", "📦"] {
                tags.push(tag(&[first, last], true, 7));
                tags.push(tag(&[first, last], false, 42));
                tags.push(tag(&[first, last], false, 8));
            }
        }
        let (mut slots, arena) = packets(&tags);
        let pivot = tag(&["单", "bc"], true, 7);
        for i in 0..=pivot.len() {
            verify(&mut slots, &arena, &tags, &pivot[..i]);
        }
        Slot::sort(&mut slots, &arena);
        tags.sort();
        for (slot, expected) in slots.iter().zip(tags) {
            assert_eq!(slot.key(&arena), expected);
        }
    }

    #[test]
    fn an_unsampled_middle_key_on_either_side_of_the_interval_is_ordered_exactly() {
        for miss in ["a", "z", ""] {
            let mut tags: Vec<_> = (0..128)
                .map(|i| tag(&["m", "duplicate"], i % 2 == 1, 128 - i))
                .collect();
            tags[65] = tag(&[miss, "duplicate"], false, 4);
            let (mut slots, arena) = packets(&tags);
            let common = Slot::shared(&slots, &arena);
            assert!(!tags[65].starts_with(common));
            verify(&mut slots, &arena, &tags, common);
            // Include the outlier and both sides of otherwise identical keys.
            for a in &slots[59..72] {
                for b in &slots[59..72] {
                    for c in &slots[59..72] {
                        if a.compare(b, &arena).is_le() && b.compare(c, &arena).is_le() {
                            assert!(a.compare(c, &arena).is_le());
                        }
                    }
                }
            }
            Slot::sort(&mut slots, &arena);
            tags.sort();
            for (slot, expected) in slots.iter().zip(tags) {
                assert_eq!(slot.key(&arena), expected);
            }
        }
    }
}
