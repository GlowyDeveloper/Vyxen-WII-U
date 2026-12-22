use crate::decoders::bitreader::LSBBitReader;
use crate::decoders::mp3_consts::*;
use crate::error::CoreError;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::{vec, vec::Vec};
use spin::Once;

pub struct HuffmanTable<T> {
    entries: Vec<(u32, u8, T)>,
    fast: Once<FastTable<T>>,
}

enum Node<T> {
    Leaf(T),
    Branch { zero: u32, one: u32 },
}

const ABSENT: u32 = u32::MAX;
const PRIMARY_BITS: u8 = 12;

#[derive(Clone, Copy)]
enum PrimarySlot<T> {
    Empty,
    Direct(T, u8),
    Escape(u16),
}

struct SecondaryTable<T> {
    extra_bits: u8,
    entries: Vec<(T, u8)>,
}

enum Layout<T> {
    Direct {
        entries: Vec<(T, u8)>,
    },
    TwoLevel {
        primary: Vec<PrimarySlot<T>>,
        secondary: Vec<SecondaryTable<T>>,
    },
}

pub struct FastTable<T> {
    max_len: u8,
    layout: Layout<T>,
}

impl<T: Copy> FastTable<T> {
    fn build(entries_src: &[(u32, u8, T)]) -> Self {
        let max_len = entries_src
            .iter()
            .map(|&(_, len, _)| len)
            .max()
            .unwrap_or(0);

        if max_len == 0 || entries_src.is_empty() {
            return FastTable {
                max_len: 0,
                layout: Layout::Direct {
                    entries: Vec::new(),
                },
            };
        }

        if max_len <= PRIMARY_BITS {
            let size = 1usize << max_len;
            let placeholder = entries_src[0].2;
            let mut table = vec![(placeholder, 0u8); size];
            for &(code, len, value) in entries_src {
                let shift = max_len - len;
                let base = (code as usize) << shift;
                let span = 1usize << shift;
                for slot in &mut table[base..base + span] {
                    *slot = (value, len);
                }
            }
            return FastTable {
                max_len,
                layout: Layout::Direct { entries: table },
            };
        }

        let primary_size = 1usize << PRIMARY_BITS;
        let mut primary = vec![PrimarySlot::Empty; primary_size];

        let mut groups: BTreeMap<u32, Vec<(u32, u8, T, u8)>> = BTreeMap::new();

        for &(code, len, value) in entries_src {
            if len <= PRIMARY_BITS {
                let shift = PRIMARY_BITS - len;
                let base = (code as usize) << shift;
                let span = 1usize << shift;
                for slot in &mut primary[base..base + span] {
                    *slot = PrimarySlot::Direct(value, len);
                }
            } else {
                let extra = len - PRIMARY_BITS;
                let prefix = code >> extra;
                let remaining = code & ((1u32 << extra) - 1);
                groups
                    .entry(prefix)
                    .or_default()
                    .push((remaining, extra, value, len));
            }
        }

        let mut secondary = Vec::with_capacity(groups.len());
        for (prefix, items) in groups {
            let extra_bits = items.iter().map(|&(_, e, _, _)| e).max().unwrap_or(0);
            let sec_size = 1usize << extra_bits;
            let placeholder = items[0].2;
            let mut sec_entries = vec![(placeholder, 0u8); sec_size];
            for &(remaining, e, value, full_len) in &items {
                let shift2 = extra_bits - e;
                let base2 = (remaining as usize) << shift2;
                let span2 = 1usize << shift2;
                for slot in &mut sec_entries[base2..base2 + span2] {
                    *slot = (value, full_len);
                }
            }
            let idx = secondary.len() as u16;
            secondary.push(SecondaryTable {
                extra_bits,
                entries: sec_entries,
            });
            primary[prefix as usize] = PrimarySlot::Escape(idx);
        }

        FastTable {
            max_len,
            layout: Layout::TwoLevel { primary, secondary },
        }
    }

    #[inline(always)]
    pub fn max_len(&self) -> u8 {
        self.max_len
    }

    #[inline(always)]
    pub fn lookup(&self, peeked: u64) -> Option<(T, u8)> {
        match &self.layout {
            Layout::Direct { entries } => {
                let (value, len) = entries[peeked as usize];
                if len == 0 { None } else { Some((value, len)) }
            }
            Layout::TwoLevel { primary, secondary } => {
                let max = self.max_len as u32;
                let idx = (peeked >> (max - PRIMARY_BITS as u32)) as usize;
                match primary[idx] {
                    PrimarySlot::Direct(value, len) => Some((value, len)),
                    PrimarySlot::Escape(i) => {
                        let sec = &secondary[i as usize];
                        let shift = max - PRIMARY_BITS as u32 - sec.extra_bits as u32;
                        let sub = ((peeked >> shift) & ((1u64 << sec.extra_bits) - 1)) as usize;
                        let (value, len) = sec.entries[sub];
                        if len == 0 { None } else { Some((value, len)) }
                    }
                    PrimarySlot::Empty => None,
                }
            }
        }
    }

    #[inline(always)]
    pub fn lookup_lsb_first(&self, peeked: u64, len: u8) -> Option<(T, u8)> {
        let msb_aligned = reverse_bits(peeked as u32, len) as u64;
        self.lookup(msb_aligned)
    }
}

#[inline(always)]
fn reverse_bits(x: u32, bits: u8) -> u32 {
    if bits == 0 {
        0
    } else {
        x.reverse_bits() >> (32 - bits as u32)
    }
}

impl<T: Copy> HuffmanTable<T> {
    pub fn from_codes(entries: &[(u32, u8, T)]) -> Result<Self, CoreError> {
        let mut nodes = vec![Node::Branch {
            zero: ABSENT,
            one: ABSENT,
        }];
        for &(code, len, value) in entries {
            let mut node_idx = 0usize;
            for bit_pos in (0..len).rev() {
                let bit = (code >> bit_pos) & 1;
                let is_last = bit_pos == 0;
                let (zero, one) = match &nodes[node_idx] {
                    Node::Branch { zero, one } => (*zero, *one),
                    Node::Leaf(_) => {
                        return Err(CoreError::InvalidHuffmanTable(
                            "prefix collision".to_string(),
                        ));
                    }
                };
                let next = if bit == 0 { zero } else { one };
                if next == ABSENT {
                    let new_idx = nodes.len() as u32;
                    nodes.push(if is_last {
                        Node::Leaf(value)
                    } else {
                        Node::Branch {
                            zero: ABSENT,
                            one: ABSENT,
                        }
                    });
                    if let Node::Branch { zero, one } = &mut nodes[node_idx] {
                        if bit == 0 {
                            *zero = new_idx
                        } else {
                            *one = new_idx
                        }
                    }
                    node_idx = new_idx as usize;
                } else {
                    if is_last {
                        return Err(CoreError::InvalidHuffmanTable("duplicate code".to_string()));
                    }
                    node_idx = next as usize;
                }
            }
        }

        drop(nodes);

        Ok(Self {
            entries: entries.to_vec(),
            fast: Once::new(),
        })
    }

    #[inline]
    pub fn fast(&self) -> &FastTable<T> {
        self.fast.get_or_init(|| FastTable::build(&self.entries))
    }
}

pub fn parse_mpg123_tree<T: Copy>(
    table: &[i16],
    decode_leaf: impl Fn(i16) -> T,
) -> Vec<(u32, u8, T)> {
    let mut out = Vec::new();
    walk(table, 0, 0, 0, &decode_leaf, &mut out);
    out
}

fn walk<T: Copy>(
    table: &[i16],
    point: usize,
    code: u32,
    len: u8,
    decode_leaf: &impl Fn(i16) -> T,
    out: &mut Vec<(u32, u8, T)>,
) {
    let val = table[point];
    if val >= 0 {
        out.push((code, len, decode_leaf(val)));
    } else {
        walk(table, point + 1, code << 1, len + 1, decode_leaf, out);
        let child1 = point + (-val) as usize + 1;
        walk(table, child1, (code << 1) | 1, len + 1, decode_leaf, out);
    }
}

pub fn decode_huffman_scalar<T: Copy>(
    reader: &mut LSBBitReader,
    table: &HuffmanTable<T>,
) -> Result<T, CoreError> {
    let fast = table.fast();
    let max_len = fast.max_len();
    let peeked = reader.peek_bits(max_len);
    let (value, len) = fast
        .lookup_lsb_first(peeked, max_len)
        .ok_or_else(|| CoreError::InvalidHuffmanTable("bad huffman code".into()))?;
    reader.consume_bits(len);
    Ok(value)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Quad {
    pub v: i32,
    pub w: i32,
    pub x: i32,
    pub y: i32,
}

#[inline]
fn decode_pair(val: i16) -> (u8, u8) {
    (((val >> 4) & 0xF) as u8, (val & 0xF) as u8)
}

#[inline]
fn decode_quad(val: i16) -> Quad {
    Quad {
        v: ((val >> 3) & 1) as i32,
        w: ((val >> 2) & 1) as i32,
        x: ((val >> 1) & 1) as i32,
        y: (val & 1) as i32,
    }
}

type HuffmanSpec = Arc<HuffmanTable<(u8, u8)>>;

pub struct Mp3Tables {
    pub big_value_tables: [Option<HuffmanSpec>; 32],
    pub linbits: [u8; 32],
    pub quad_table_a: HuffmanTable<Quad>,
    pub quad_table_b: HuffmanTable<Quad>,
}

impl Mp3Tables {
    pub fn new() -> Result<Self, CoreError> {
        let mut big_value_tables: [Option<HuffmanSpec>; 32] = Default::default();
        let mut linbits = [0u8; 32];

        fn build(src: &[i16]) -> Result<HuffmanSpec, CoreError> {
            let entries = parse_mpg123_tree(src, decode_pair);
            Ok(Arc::new(HuffmanTable::from_codes(&entries)?))
        }

        let tab1 = build(TAB1)?;
        let tab2 = build(TAB2)?;
        let tab3 = build(TAB3)?;
        let tab5 = build(TAB5)?;
        let tab6 = build(TAB6)?;
        let tab7 = build(TAB7)?;
        let tab8 = build(TAB8)?;
        let tab9 = build(TAB9)?;
        let tab10 = build(TAB10)?;
        let tab11 = build(TAB11)?;
        let tab12 = build(TAB12)?;
        let tab13 = build(TAB13)?;
        let tab15 = build(TAB15)?;
        let tab16 = build(TAB16)?;
        let tab24 = build(TAB24)?;

        let specs: [(Option<&HuffmanSpec>, u8); 32] = [
            (None, 0),
            (Some(&tab1), 0),
            (Some(&tab2), 0),
            (Some(&tab3), 0),
            (None, 0),
            (Some(&tab5), 0),
            (Some(&tab6), 0),
            (Some(&tab7), 0),
            (Some(&tab8), 0),
            (Some(&tab9), 0),
            (Some(&tab10), 0),
            (Some(&tab11), 0),
            (Some(&tab12), 0),
            (Some(&tab13), 0),
            (None, 0),
            (Some(&tab15), 0),
            (Some(&tab16), 1),
            (Some(&tab16), 2),
            (Some(&tab16), 3),
            (Some(&tab16), 4),
            (Some(&tab16), 6),
            (Some(&tab16), 8),
            (Some(&tab16), 10),
            (Some(&tab16), 13),
            (Some(&tab24), 4),
            (Some(&tab24), 5),
            (Some(&tab24), 6),
            (Some(&tab24), 7),
            (Some(&tab24), 8),
            (Some(&tab24), 9),
            (Some(&tab24), 11),
            (Some(&tab24), 13),
        ];

        for (i, (src, lb)) in specs.iter().enumerate() {
            linbits[i] = *lb;
            if let Some(src) = src {
                big_value_tables[i] = Some(Arc::clone(src));
            }
        }

        let quad_a = parse_mpg123_tree(TAB_C0, decode_quad);
        let quad_b = parse_mpg123_tree(TAB_C1, decode_quad);

        Ok(Self {
            big_value_tables,
            linbits,
            quad_table_a: HuffmanTable::from_codes(&quad_a)?,
            quad_table_b: HuffmanTable::from_codes(&quad_b)?,
        })
    }
}
