//! Pure-Rust macOS Finder `.DS_Store` Buddy Allocator + B-tree generator for DMG layouts.

use std::cmp::Ordering;

use plist::{Dictionary, Value};

use crate::error::{BundlerError, Result};

const BUDDY_ALIGNMENT_HEADER: u32 = 1;
const BUDDY_MAGIC: &[u8; 4] = b"Bud1";
const ALLOCATOR_SPACE_LEN: usize = 0x2000; // 8 KiB allocator address space
const ROOT_BLOCK_OFFSET: usize = 0x0800;
const ROOT_BLOCK_SIZE: usize = 0x0800; // 2048 bytes (2^11)
const ROOT_BLOCK_WIDTH: u32 = 11;
const DSDB_BLOCK_OFFSET: usize = 0x0020;
const DSDB_BLOCK_WIDTH: u32 = 5; // 32 bytes (2^5)
const BTREE_NODE_OFFSET: usize = 0x1000;
const BTREE_PAGE_SIZE: usize = 0x1000; // 4096 bytes (2^12)
const BTREE_NODE_WIDTH: u32 = 12;

/// Declarative Finder window & icon layout for a mounted DMG volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmgWindowLayout {
    pub app_entry_name: String,
    pub window_width: u32,
    pub window_height: u32,
    pub icon_size: u32,
    pub app_icon_pos: (u32, u32),
    pub applications_icon_pos: (u32, u32),
}

impl DmgWindowLayout {
    /// Builds a balanced two-icon DMG drag-to-Applications layout for `app_entry_name`.
    pub fn standard(
        app_entry_name: impl Into<String>,
        window_width: u32,
        window_height: u32,
        icon_size: u32,
    ) -> Self {
        let w = window_width.max(420);
        let h = window_height.max(280);
        let center_y = (h as f32 * 0.48) as u32;
        Self {
            app_entry_name: app_entry_name.into(),
            window_width: w,
            window_height: h,
            icon_size: icon_size.clamp(32, 256),
            app_icon_pos: ((w as f32 * 0.28) as u32, center_y),
            applications_icon_pos: ((w as f32 * 0.72) as u32, center_y),
        }
    }
}

#[derive(Debug, Clone)]
enum RecordValue {
    Type([u8; 4]),
    Blob(Vec<u8>),
}

#[derive(Debug, Clone)]
struct DsStoreRecord {
    filename: String,
    structure_id: [u8; 4],
    value: RecordValue,
}

impl DsStoreRecord {
    fn cmp_key(&self, other: &Self) -> Ordering {
        let a_lower = self.filename.to_lowercase();
        let b_lower = other.filename.to_lowercase();
        let a_utf16 = a_lower.encode_utf16();
        let b_utf16 = b_lower.encode_utf16();
        a_utf16
            .cmp(b_utf16)
            .then_with(|| self.structure_id.cmp(&other.structure_id))
    }

    fn encode(&self, out: &mut Vec<u8>) {
        let utf16: Vec<u16> = self.filename.encode_utf16().collect();
        out.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
        for unit in utf16 {
            out.extend_from_slice(&unit.to_be_bytes());
        }
        out.extend_from_slice(&self.structure_id);
        match &self.value {
            RecordValue::Type(fourcc) => {
                out.extend_from_slice(b"type");
                out.extend_from_slice(fourcc);
            }
            RecordValue::Blob(bytes) => {
                out.extend_from_slice(b"blob");
                out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                out.extend_from_slice(bytes);
            }
        }
    }
}

/// Generates a valid binary `.DS_Store` buffer encoding the Finder icon view,
/// window bounds, and icon positions for `<Product>.app` and `Applications`.
pub fn generate_ds_store(layout: &DmgWindowLayout) -> Result<Vec<u8>> {
    let mut records = vec![
        DsStoreRecord {
            filename: ".".to_string(),
            structure_id: *b"bwsp",
            value: RecordValue::Blob(encode_bwsp_plist(layout)?),
        },
        DsStoreRecord {
            filename: ".".to_string(),
            structure_id: *b"icvp",
            value: RecordValue::Blob(encode_icvp_plist(layout)?),
        },
        DsStoreRecord {
            filename: ".".to_string(),
            structure_id: *b"vstl",
            value: RecordValue::Type(*b"icnv"),
        },
        DsStoreRecord {
            filename: layout.app_entry_name.clone(),
            structure_id: *b"Iloc",
            value: RecordValue::Blob(encode_iloc(layout.app_icon_pos)),
        },
        DsStoreRecord {
            filename: "Applications".to_string(),
            structure_id: *b"Iloc",
            value: RecordValue::Blob(encode_iloc(layout.applications_icon_pos)),
        },
    ];

    records.sort_by(DsStoreRecord::cmp_key);

    // Encode B-tree leaf node (block 2).
    let mut leaf = Vec::with_capacity(BTREE_PAGE_SIZE);
    leaf.extend_from_slice(&0u32.to_be_bytes()); // P = 0 => leaf node
    leaf.extend_from_slice(&(records.len() as u32).to_be_bytes());
    for rec in &records {
        rec.encode(&mut leaf);
    }
    if leaf.len() > BTREE_PAGE_SIZE {
        return Err(BundlerError::InvalidConfig {
            message: format!(
                ".DS_Store B-tree leaf payload ({} bytes) exceeded page size ({BTREE_PAGE_SIZE})",
                leaf.len()
            ),
        });
    }

    // Encode DSDB superblock (block 1).
    let mut dsdb = Vec::with_capacity(20);
    dsdb.extend_from_slice(&2u32.to_be_bytes()); // root_node_id = block 2
    dsdb.extend_from_slice(&0u32.to_be_bytes()); // levels = 0 (single leaf root)
    dsdb.extend_from_slice(&(records.len() as u32).to_be_bytes()); // record_count
    dsdb.extend_from_slice(&1u32.to_be_bytes()); // node_count
    dsdb.extend_from_slice(&(BTREE_PAGE_SIZE as u32).to_be_bytes()); // page_size

    // Encode Buddy Allocator root block (block 0): block address table + TOC + free lists.
    let mut root = Vec::with_capacity(ROOT_BLOCK_SIZE);
    let block_count = 3u32;
    root.extend_from_slice(&block_count.to_be_bytes());
    root.extend_from_slice(&0u32.to_be_bytes()); // unknown/padding

    // Block address table is stored in 256-entry pages.
    let block0_addr = (ROOT_BLOCK_OFFSET as u32) | ROOT_BLOCK_WIDTH;
    let block1_addr = (DSDB_BLOCK_OFFSET as u32) | DSDB_BLOCK_WIDTH;
    let block2_addr = (BTREE_NODE_OFFSET as u32) | BTREE_NODE_WIDTH;
    root.extend_from_slice(&block0_addr.to_be_bytes());
    root.extend_from_slice(&block1_addr.to_be_bytes());
    root.extend_from_slice(&block2_addr.to_be_bytes());
    for _ in 3..256 {
        root.extend_from_slice(&0u32.to_be_bytes());
    }

    // Directory TOC: 1 entry mapping "DSDB" -> block 1.
    root.extend_from_slice(&1u32.to_be_bytes());
    root.push(4u8);
    root.extend_from_slice(b"DSDB");
    root.extend_from_slice(&1u32.to_be_bytes());

    // 32 buddy free lists for block widths 0..32 covering every unused region of [0x0000..0x2000).
    for width in 0u32..32 {
        let free_offset: Option<u32> = match width {
            6 => Some(0x0040),
            7 => Some(0x0080),
            8 => Some(0x0100),
            9 => Some(0x0200),
            10 => Some(0x0400),
            _ => None,
        };
        if let Some(off) = free_offset {
            root.extend_from_slice(&1u32.to_be_bytes());
            root.extend_from_slice(&off.to_be_bytes());
        } else {
            root.extend_from_slice(&0u32.to_be_bytes());
        }
    }

    // Assemble final `.DS_Store` buffer: 4-byte alignment header + 8 KiB allocator space.
    let mut file = vec![0u8; 4 + ALLOCATOR_SPACE_LEN];
    file[0..4].copy_from_slice(&BUDDY_ALIGNMENT_HEADER.to_be_bytes());

    // Buddy header at allocator offset 0 (file offset 4).
    let alloc = &mut file[4..];
    alloc[0..4].copy_from_slice(BUDDY_MAGIC);
    alloc[4..8].copy_from_slice(&(ROOT_BLOCK_OFFSET as u32).to_be_bytes());
    alloc[8..12].copy_from_slice(&(ROOT_BLOCK_SIZE as u32).to_be_bytes());
    alloc[12..16].copy_from_slice(&(ROOT_BLOCK_OFFSET as u32).to_be_bytes());

    // Write blocks 1 (DSDB), 0 (TOC root), and 2 (B-tree leaf).
    alloc[DSDB_BLOCK_OFFSET..DSDB_BLOCK_OFFSET + dsdb.len()].copy_from_slice(&dsdb);
    alloc[ROOT_BLOCK_OFFSET..ROOT_BLOCK_OFFSET + root.len()].copy_from_slice(&root);
    alloc[BTREE_NODE_OFFSET..BTREE_NODE_OFFSET + leaf.len()].copy_from_slice(&leaf);

    Ok(file)
}

fn encode_iloc((x, y): (u32, u32)) -> Vec<u8> {
    let mut out = Vec::with_capacity(16);
    out.extend_from_slice(&x.to_be_bytes());
    out.extend_from_slice(&y.to_be_bytes());
    out.extend_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    out.extend_from_slice(&0xFFFF_0000u32.to_be_bytes());
    out
}

fn encode_bwsp_plist(layout: &DmgWindowLayout) -> Result<Vec<u8>> {
    let mut dict = Dictionary::new();
    dict.insert("ContainerShowSidebar".to_string(), Value::Boolean(false));
    dict.insert("ShowPathbar".to_string(), Value::Boolean(false));
    dict.insert("ShowSidebar".to_string(), Value::Boolean(false));
    dict.insert("ShowStatusBar".to_string(), Value::Boolean(false));
    dict.insert("ShowTabView".to_string(), Value::Boolean(false));
    dict.insert("ShowToolbar".to_string(), Value::Boolean(false));
    dict.insert(
        "WindowBounds".to_string(),
        Value::String(format!(
            "{{{{200, 120}}, {{{}, {}}}}}",
            layout.window_width, layout.window_height
        )),
    );

    let mut buf = Vec::new();
    plist::to_writer_binary(&mut buf, &Value::Dictionary(dict))?;
    Ok(buf)
}

fn encode_icvp_plist(layout: &DmgWindowLayout) -> Result<Vec<u8>> {
    let mut dict = Dictionary::new();
    dict.insert("arrangeBy".to_string(), Value::String("none".to_string()));
    dict.insert("backgroundType".to_string(), Value::Integer(0.into()));
    dict.insert("gridOffsetX".to_string(), Value::Real(0.0));
    dict.insert("gridOffsetY".to_string(), Value::Real(0.0));
    dict.insert("gridSpacing".to_string(), Value::Real(100.0));
    dict.insert(
        "iconSize".to_string(),
        Value::Real(f64::from(layout.icon_size)),
    );
    dict.insert("labelOnBottom".to_string(), Value::Boolean(true));
    dict.insert("showIconPreview".to_string(), Value::Boolean(true));
    dict.insert("showItemInfo".to_string(), Value::Boolean(false));
    dict.insert("textSize".to_string(), Value::Real(12.0));
    dict.insert("viewOptionsVersion".to_string(), Value::Integer(1.into()));

    let mut buf = Vec::new();
    plist::to_writer_binary(&mut buf, &Value::Dictionary(dict))?;
    Ok(buf)
}
