use anyhow::{bail, Result};
use crc32fast::Hasher;
use std::io::{Read, Write};

pub const MAGIC: &[u8; 4] = b"DTX3";
pub const VERSION: u8 = 4;
pub const VERSION_FAST: u8 = 5;
pub const VERSION_AURORA: u8 = 6;
pub const VERSION_DEUTERIUM: u8 = 7;
pub const VERSION_FAST_SPEED: u8 = 8;
// Versiones para perfiles manuales; 8 se conserva para FAST-S.
pub const VERSION_PROTIUM: u8 = 10;
pub const VERSION_TRITIUM: u8 = 11;
pub const VERSION_LITHIUM: u8 = 12;
pub const VERSION_BERILIUM: u8 = 13;
pub const VERSION_BORON: u8 = 14;
pub const VERSION_CARBON: u8 = 15;
pub const VERSION_NITROGEN: u8 = 16;
pub const VERSION_OXYGEN: u8 = 17;
// Versiones usadas por el proyecto previo: 8 sin FLAG_FAST_SPEED era Protium;
// 9 era Tritium. Se siguen leyendo para mantener compatibilidad.
const VERSION_LEGACY_TRITIUM: u8 = 9;

pub const FLAG_HAS_TOKENIZER: u8 = 0b0000_0001;
pub const FLAG_RAW: u8 = 0b0000_0010;
pub const FLAG_FAST: u8 = 0b0000_0100;
pub const FLAG_IDS_U16: u8 = 0b0000_1000;
pub const FLAG_IDS_U8: u8 = 0b0001_0000;
pub const FLAG_AURORA: u8 = 0b0010_0000;
pub const FLAG_DEUTERIUM: u8 = 0b0100_0000;
pub const FLAG_FAST_SPEED: u8 = 0b1000_0000;

#[derive(Debug, Clone)]
pub struct DtxHeader {
    pub version: u8,
    pub orig_size: u64,
    pub tokenizer_size: u32,
    pub payload_size: u32,
    pub crc32: u32,
    pub flags: u8,
}

impl DtxHeader {
    pub const SIZE: usize = 4 + 1 + 8 + 4 + 4 + 4 + 1;
    pub fn write<W: Write>(&self, w: &mut W) -> Result<()> {
        w.write_all(MAGIC)?;
        w.write_all(&[self.version])?;
        w.write_all(&self.orig_size.to_le_bytes())?;
        w.write_all(&self.tokenizer_size.to_le_bytes())?;
        w.write_all(&self.payload_size.to_le_bytes())?;
        w.write_all(&self.crc32.to_le_bytes())?;
        w.write_all(&[self.flags])?;
        Ok(())
    }
    pub fn read<R: Read>(r: &mut R) -> Result<Self> {
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic)?;
        if &magic != MAGIC {
            bail!("Magic incorrecto: no es un archivo DTX");
        }
        let mut ver = [0u8; 1];
        r.read_exact(&mut ver)?;
        let version = ver[0];
        let mut buf8 = [0u8; 8];
        r.read_exact(&mut buf8)?;
        let orig_size = u64::from_le_bytes(buf8);
        let mut buf4 = [0u8; 4];
        r.read_exact(&mut buf4)?;
        let tokenizer_size = u32::from_le_bytes(buf4);
        r.read_exact(&mut buf4)?;
        let payload_size = u32::from_le_bytes(buf4);
        r.read_exact(&mut buf4)?;
        let crc32 = u32::from_le_bytes(buf4);
        let flags = match version {
            3 => FLAG_HAS_TOKENIZER,
            4..=17 => {
                let mut f = [0u8; 1];
                r.read_exact(&mut f)?;
                f[0]
            }
            other => bail!("Version {} no soportada (se aceptan 3 a 17)", other),
        };
        Ok(Self {
            version,
            orig_size,
            tokenizer_size,
            payload_size,
            crc32,
            flags,
        })
    }
    pub fn has_tokenizer(&self) -> bool {
        self.flags & FLAG_HAS_TOKENIZER != 0
    }
    pub fn is_raw(&self) -> bool {
        self.flags & FLAG_RAW != 0
    }
    pub fn is_fast(&self) -> bool {
        self.flags & FLAG_FAST != 0
    }
    pub fn is_aurora(&self) -> bool {
        self.flags & FLAG_AURORA != 0
    }
    pub fn is_deuterium(&self) -> bool {
        self.flags & FLAG_DEUTERIUM != 0
    }
    pub fn is_fast_speed(&self) -> bool {
        self.flags & FLAG_FAST_SPEED != 0
    }
    pub fn is_protium(&self) -> bool {
        self.version == VERSION_PROTIUM
            || (self.version == VERSION_FAST_SPEED && !self.is_fast_speed())
    }
    pub fn is_tritium(&self) -> bool {
        self.version == VERSION_TRITIUM || self.version == VERSION_LEGACY_TRITIUM
    }
    pub fn is_lithium(&self) -> bool {
        self.version == VERSION_LITHIUM
    }
    pub fn is_berilium(&self) -> bool {
        self.version == VERSION_BERILIUM
    }
    pub fn is_boron(&self) -> bool {
        self.version == VERSION_BORON
    }
    pub fn is_carbon(&self) -> bool {
        self.version == VERSION_CARBON
    }
    pub fn is_nitrogen(&self) -> bool {
        self.version == VERSION_NITROGEN
    }
    pub fn is_oxygen(&self) -> bool {
        self.version == VERSION_OXYGEN
    }
}

pub fn compute_crc32(data: &[u8]) -> u32 {
    let mut hasher = Hasher::new();
    hasher.update(data);
    hasher.finalize()
}
