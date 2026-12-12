use super::*;

// ---------------------------------------------------------------------------------------------
// generic element handling
// ---------------------------------------------------------------------------------------------

pub(super) trait Elem: Clone + Default {
    fn is_zero(&self) -> bool;
    fn put(&self, w: &mut BinWriter);
    fn get(r: &mut BinReader<'_>, b: u8) -> Result<Self, EmueraError>;
}

impl Elem for i64 {
    fn is_zero(&self) -> bool {
        *self == 0
    }

    fn put(&self, w: &mut BinWriter) {
        w.m_int(*self);
    }

    fn get(r: &mut BinReader<'_>, b: u8) -> Result<Self, EmueraError> {
        r.int_from_first_byte(b)
    }
}

impl Elem for Option<String> {
    fn is_zero(&self) -> bool {
        self.as_deref().is_none_or(str::is_empty)
    }

    fn put(&self, w: &mut BinWriter) {
        w.u8(EB_STRING);
        w.string(self.as_deref().unwrap_or(""));
    }

    fn get(r: &mut BinReader<'_>, b: u8) -> Result<Self, EmueraError> {
        if b == EB_STRING {
            Ok(norm_str(r.string()?))
        } else {
            Err(file_err("バイナリデータの異常"))
        }
    }
}

pub(super) fn norm_str(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

/// A value to be written with its variable key.
pub(super) enum SaveVal<'a> {
    Int(i64),
    Str(&'a str),
    I1(&'a [i64]),
    I2(usize, usize, &'a [i64]),
    I3(usize, usize, usize, &'a [i64]),
    S1(&'a [Option<String>]),
    S2(usize, usize, &'a [Option<String>]),
    S3(usize, usize, usize, &'a [Option<String>]),
}

/// A destination of a read value.
pub(super) enum LoadTarget<'a> {
    Int(&'a mut i64),
    Str(&'a mut Option<String>),
    I1(&'a mut [i64]),
    I2(&'a mut Array2D<i64>),
    I3(&'a mut Array3D<i64>),
    S1(&'a mut [Option<String>]),
    S2(&'a mut Array2D<Option<String>>),
    S3(&'a mut Array3D<Option<String>>),
}

// ---------------------------------------------------------------------------------------------
// binary writer
// ---------------------------------------------------------------------------------------------

pub(super) struct BinWriter {
    pub(super) buf: Vec<u8>,
}

impl BinWriter {
    pub(super) fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub(super) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub(super) fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    /// `BinaryWriter.Write(string)`: 7-bit encoded byte length followed by UTF-16LE data.
    pub(super) fn string(&mut self, s: &str) {
        let units: Vec<u16> = s.encode_utf16().collect();
        let mut len = units.len() * 2;
        loop {
            let b = (len & 0x7F) as u8;
            len >>= 7;
            if len != 0 {
                self.buf.push(b | 0x80);
            } else {
                self.buf.push(b);
                break;
            }
        }
        for u in units {
            self.buf.extend_from_slice(&u.to_le_bytes());
        }
    }

    pub(super) fn header(&mut self) {
        self.buf.extend_from_slice(&BD_HEADER.to_le_bytes());
        self.buf.extend_from_slice(&BD_VERSION_1808.to_le_bytes());
        self.buf.extend_from_slice(&0u32.to_le_bytes());
    }

    pub(super) fn finish(self, config: &Config) -> Result<Vec<u8>, EmueraError> {
        if !(config.system_save_in_binary && config.zip_save_data) {
            return Ok(self.buf);
        }
        let mut header = self.buf[..16].to_vec();
        header[..8].copy_from_slice(&BD_HEADER_ZIP.to_le_bytes());
        let mut encoder = GzEncoder::new(header, Compression::default());
        encoder.write_all(&self.buf[16..])?;
        Ok(encoder.finish()?)
    }

    pub(super) fn file_type(&mut self, t: EraSaveFileType) {
        self.u8(t.to_byte());
    }

    /// System integer: not compressed.
    pub(super) fn int64(&mut self, v: i64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn m_int(&mut self, v: i64) {
        if (0..=i64::from(EB_BYTE)).contains(&v) {
            self.u8(v as u8);
        } else if let Ok(x) = i16::try_from(v) {
            self.u8(EB_INT16);
            self.buf.extend_from_slice(&x.to_le_bytes());
        } else if let Ok(x) = i32::try_from(v) {
            self.u8(EB_INT32);
            self.buf.extend_from_slice(&x.to_le_bytes());
        } else {
            self.u8(EB_INT64);
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// arr1 omits the trailing run of defaults, including an entirely default array.
    pub(super) fn default_arr1_with_key(&mut self, key: &str, is_int: bool, len: usize) {
        self.u8(if is_int { T_INT_ARRAY } else { T_STR_ARRAY });
        self.string(key);
        self.i32(len as i32);
        self.u8(EB_EOD);
    }

    pub(super) fn arr1<T: Elem>(&mut self, a: &[T]) {
        self.arr1_prefix(a, a.len());
    }

    pub(super) fn arr1_prefix<T: Elem>(&mut self, a: &[T], len: usize) {
        debug_assert!(a.len() <= len);
        self.i32(len as i32);
        let mut zero = 0i64;
        for v in a {
            if v.is_zero() {
                zero += 1;
            } else {
                if zero > 0 {
                    self.u8(EB_ZERO);
                    self.m_int(zero);
                    zero = 0;
                }
                v.put(self);
            }
        }
        self.u8(EB_EOD);
    }

    pub(super) fn arr2<T: Elem>(&mut self, d0: usize, d1: usize, a: &[T]) {
        self.i32(d0 as i32);
        self.i32(d1 as i32);
        if a.is_empty() {
            self.u8(EB_EOD);
            return;
        }
        let mut zero = 0i64;
        let mut all_zero = 0i64;
        for x in 0..d0 {
            for y in 0..d1 {
                let v = &a[x * d1 + y];
                if v.is_zero() {
                    zero += 1;
                } else {
                    if all_zero > 0 {
                        self.u8(EB_ZEROA1);
                        self.m_int(all_zero);
                        all_zero = 0;
                    }
                    if zero > 0 {
                        self.u8(EB_ZERO);
                        self.m_int(zero);
                        zero = 0;
                    }
                    v.put(self);
                }
            }
            if zero == d1 as i64 {
                all_zero += 1;
            } else {
                self.u8(EB_EOA1);
            }
            zero = 0;
        }
        self.u8(EB_EOD);
    }

    pub(super) fn arr3<T: Elem>(&mut self, d0: usize, d1: usize, d2: usize, a: &[T]) {
        self.i32(d0 as i32);
        self.i32(d1 as i32);
        self.i32(d2 as i32);
        if a.is_empty() {
            self.u8(EB_EOD);
            return;
        }
        let mut zero = 0i64;
        let mut all_zero = 0i64;
        let mut all_zero_2d = 0i64;
        for x in 0..d0 {
            for y in 0..d1 {
                for z in 0..d2 {
                    let v = &a[(x * d1 + y) * d2 + z];
                    if v.is_zero() {
                        zero += 1;
                    } else {
                        if all_zero_2d > 0 {
                            self.u8(EB_ZEROA2);
                            self.m_int(all_zero_2d);
                            all_zero_2d = 0;
                        }
                        if all_zero > 0 {
                            self.u8(EB_ZEROA1);
                            self.m_int(all_zero);
                            all_zero = 0;
                        }
                        if zero > 0 {
                            self.u8(EB_ZERO);
                            self.m_int(zero);
                            zero = 0;
                        }
                        v.put(self);
                    }
                }
                if zero == d2 as i64 {
                    all_zero += 1;
                } else {
                    self.u8(EB_EOA1);
                }
                zero = 0;
            }
            if all_zero == d1 as i64 {
                all_zero_2d += 1;
            } else {
                self.u8(EB_EOA2);
            }
            all_zero = 0;
        }
        self.u8(EB_EOD);
    }

    pub(super) fn with_key(&mut self, key: &str, v: &SaveVal<'_>) {
        match v {
            SaveVal::Int(x) => {
                self.u8(T_INT);
                self.string(key);
                self.m_int(*x);
            }
            SaveVal::Str(s) => {
                self.u8(T_STR);
                self.string(key);
                self.string(s);
            }
            SaveVal::I1(a) => {
                self.u8(T_INT_ARRAY);
                self.string(key);
                self.arr1(a);
            }
            SaveVal::I2(d0, d1, a) => {
                self.u8(T_INT_ARRAY_2D);
                self.string(key);
                self.arr2(*d0, *d1, a);
            }
            SaveVal::I3(d0, d1, d2, a) => {
                self.u8(T_INT_ARRAY_3D);
                self.string(key);
                self.arr3(*d0, *d1, *d2, a);
            }
            SaveVal::S1(a) => {
                self.u8(T_STR_ARRAY);
                self.string(key);
                self.arr1(a);
            }
            SaveVal::S2(d0, d1, a) => {
                self.u8(T_STR_ARRAY_2D);
                self.string(key);
                self.arr2(*d0, *d1, a);
            }
            SaveVal::S3(d0, d1, d2, a) => {
                self.u8(T_STR_ARRAY_3D);
                self.string(key);
                self.arr3(*d0, *d1, *d2, a);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// binary reader
// ---------------------------------------------------------------------------------------------

pub(super) struct BinReader<'a> {
    pub(super) buf: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> BinReader<'a> {
    /// `EraBinaryDataReader.CreateReader`: `Ok(None)` when the data does not start with the
    /// binary magic header, or `Err` when the binary header itself is malformed or unsupported.
    pub(super) fn create(buf: &'a [u8]) -> Result<Option<Self>, EmueraError> {
        if !buf.starts_with(&BD_HEADER.to_le_bytes()) {
            return Ok(None);
        }
        if buf.len() < 16 {
            return Err(file_err(MSG_BROKEN));
        }
        let mut r = Self { buf, pos: 8 };
        let version = r.u32().map_err(|_| file_err(MSG_BROKEN))?;
        if version != BD_VERSION_1808 {
            return Err(file_err(MSG_BROKEN));
        }
        let count = r.u32().map_err(|_| file_err(MSG_BROKEN))?;
        let skip = usize::try_from(count)
            .ok()
            .and_then(|c| c.checked_mul(4))
            .ok_or_else(|| file_err(MSG_BROKEN))?;
        r.take(skip).map_err(|_| file_err(MSG_BROKEN))?;
        Ok(Some(r))
    }

    pub(super) fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub(super) fn take(&mut self, n: usize) -> Result<&'a [u8], EmueraError> {
        let end = self.pos.checked_add(n).ok_or_else(eof_err)?;
        let s = self.buf.get(self.pos..end).ok_or_else(eof_err)?;
        self.pos = end;
        Ok(s)
    }

    pub(super) fn u8(&mut self) -> Result<u8, EmueraError> {
        Ok(self.take(1)?[0])
    }

    pub(super) fn u32(&mut self) -> Result<u32, EmueraError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }

    pub(super) fn i16(&mut self) -> Result<i16, EmueraError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().expect("2 bytes")))
    }

    pub(super) fn i32(&mut self) -> Result<i32, EmueraError> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")))
    }

    pub(super) fn i64(&mut self) -> Result<i64, EmueraError> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().expect("8 bytes")))
    }

    pub(super) fn string(&mut self) -> Result<String, EmueraError> {
        let mut len = 0usize;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            if shift == 28 && (b & 0xF0) != 0 {
                return Err(file_err("バイナリデータの異常"));
            }
            len |= usize::from(b & 0x7F) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        if !len.is_multiple_of(2) {
            return Err(file_err("バイナリデータの異常"));
        }
        let bytes = self.take(len)?;
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        Ok(String::from_utf16_lossy(&units))
    }

    pub(super) fn file_type(&mut self) -> Result<EraSaveFileType, EmueraError> {
        EraSaveFileType::from_byte(self.u8()?).ok_or_else(|| file_err("ファイルデータ型異常"))
    }

    pub(super) fn int_from_first_byte(&mut self, b: u8) -> Result<i64, EmueraError> {
        match b {
            b if b <= EB_BYTE => Ok(i64::from(b)),
            EB_INT16 => Ok(i64::from(self.i16()?)),
            EB_INT32 => Ok(i64::from(self.i32()?)),
            EB_INT64 => self.i64(),
            _ => Err(file_err("バイナリデータの異常")),
        }
    }

    pub(super) fn read_int(&mut self) -> Result<i64, EmueraError> {
        let b = self.u8()?;
        self.int_from_first_byte(b)
    }

    pub(super) fn count(&mut self) -> Result<usize, EmueraError> {
        let n = self.read_int()?;
        usize::try_from(n).map_err(|_| file_err("バイナリデータの異常"))
    }

    pub(super) fn dim(&mut self) -> Result<usize, EmueraError> {
        let n = self.i32()?;
        usize::try_from(n).map_err(|_| file_err("バイナリデータの異常"))
    }

    /// `ReadVariableCode`: `(key, type)`; the key is `None` for separators/terminators.
    pub(super) fn variable_code(&mut self) -> Result<(Option<String>, u8), EmueraError> {
        let t = self.u8()?;
        if matches!(t, T_EOC | T_EOF | T_SEPARATOR) {
            return Ok((None, t));
        }
        Ok((Some(self.string()?), t))
    }

    pub(super) fn advance_axis(coordinate: usize, count: usize, dim: usize) -> Result<usize, EmueraError> {
        coordinate.checked_add(count).filter(|&next| next <= dim).ok_or_else(|| file_err("バイナリデータの異常"))
    }

    /// Look past the dimension without consuming it. read_arr1 still validates it.
    pub(super) fn is_default_arr1(&self, ty: u8) -> bool {
        matches!(ty, T_INT_ARRAY | T_STR_ARRAY) && self.buf.get(self.pos + 4) == Some(&EB_EOD)
    }

    pub(super) fn read_arr1<T: Elem>(&mut self, mut dst: Option<&mut [T]>) -> Result<(), EmueraError> {
        if let Some(t) = &mut dst {
            t.fill(T::default());
        }
        let d0 = self.dim()?;
        let mut x = 0;
        loop {
            match self.u8()? {
                EB_EOD => return Ok(()),
                EB_ZERO => x = Self::advance_axis(x, self.count()?, d0)?,
                b => {
                    if x >= d0 {
                        return Err(file_err("バイナリデータの異常"));
                    }
                    let value = T::get(self, b)?;
                    if let Some(slot) = dst.as_deref_mut().and_then(|t| t.get_mut(x)) {
                        *slot = value;
                    }
                    x += 1;
                }
            }
        }
    }

    pub(super) fn read_arr2<T: Elem + ZeroDefault>(&mut self, mut dst: Option<&mut Array2D<T>>) -> Result<(), EmueraError> {
        let d0 = self.dim()?;
        let d1 = self.dim()?;
        if let Some(arr) = dst.as_deref_mut()
            && arr.is_allocated()
        {
            if arr.d0 < d0 || arr.d1 < d1 {
                let clear0 = arr.d0.min(d0);
                let clear1 = arr.d1.min(d1);
                let t1 = arr.d1;
                let slice = arr.ensure_data_mut();
                for x in 0..clear0 {
                    for y in 0..clear1 {
                        slice[x * t1 + y] = T::default();
                    }
                }
            } else {
                arr.clear_to_default();
            }
        }
        let mut x = 0;
        let mut y = 0;
        loop {
            match self.u8()? {
                EB_EOD => return Ok(()),
                b @ (EB_ZEROA1 | EB_EOA1) => {
                    let count = if b == EB_EOA1 { 1 } else { self.count()? };
                    x = Self::advance_axis(x, count, d0)?;
                    y = 0;
                }
                EB_ZERO => y = Self::advance_axis(y, self.count()?, d1)?,
                b => {
                    if x >= d0 || y >= d1 {
                        return Err(file_err("バイナリデータの異常"));
                    }
                    let value = T::get(self, b)?;
                    if let Some(arr) = dst.as_deref_mut() {
                        arr.set(x, y, value);
                    }
                    y += 1;
                }
            }
        }
    }

    pub(super) fn read_arr3<T: Elem + ZeroDefault>(&mut self, mut dst: Option<&mut Array3D<T>>) -> Result<(), EmueraError> {
        let d0 = self.dim()?;
        let d1 = self.dim()?;
        let d2 = self.dim()?;
        if let Some(arr) = dst.as_deref_mut()
            && arr.is_allocated()
        {
            if arr.d0 < d0 || arr.d1 < d1 || arr.d2 < d2 {
                let clear0 = arr.d0.min(d0);
                let clear1 = arr.d1.min(d1);
                let clear2 = arr.d2.min(d2);
                let t1 = arr.d1;
                let t2 = arr.d2;
                let slice = arr.ensure_data_mut();
                for x in 0..clear0 {
                    for y in 0..clear1 {
                        for z in 0..clear2 {
                            slice[(x * t1 + y) * t2 + z] = T::default();
                        }
                    }
                }
            } else {
                arr.clear_to_default();
            }
        }
        let mut x = 0;
        let mut y = 0;
        let mut z = 0;
        loop {
            match self.u8()? {
                EB_EOD => return Ok(()),
                b @ (EB_ZEROA2 | EB_EOA2) => {
                    let count = if b == EB_EOA2 { 1 } else { self.count()? };
                    x = Self::advance_axis(x, count, d0)?;
                    y = 0;
                    z = 0;
                }
                b @ (EB_ZEROA1 | EB_EOA1) => {
                    let count = if b == EB_EOA1 { 1 } else { self.count()? };
                    y = Self::advance_axis(y, count, d1)?;
                    z = 0;
                }
                EB_ZERO => z = Self::advance_axis(z, self.count()?, d2)?,
                b => {
                    if x >= d0 || y >= d1 || z >= d2 {
                        return Err(file_err("バイナリデータの異常"));
                    }
                    let value = T::get(self, b)?;
                    if let Some(arr) = dst.as_deref_mut() {
                        arr.set(x, y, z, value);
                    }
                    z += 1;
                }
            }
        }
    }

    /// Reads one value of type `ty`; stores it into `target` when the shapes match, otherwise the
    /// value is read and discarded.
    pub(super) fn read_value(&mut self, ty: u8, target: Option<LoadTarget<'_>>) -> Result<(), EmueraError> {
        match ty {
            T_INT => {
                let v = self.read_int()?;
                if let Some(LoadTarget::Int(t)) = target {
                    *t = v;
                }
            }
            T_STR => {
                let s = self.string()?;
                if let Some(LoadTarget::Str(t)) = target {
                    *t = norm_str(s);
                }
            }
            T_INT_ARRAY => self.read_arr1(match target {
                Some(LoadTarget::I1(t)) => Some(t),
                _ => None,
            })?,
            T_INT_ARRAY_2D => self.read_arr2(match target {
                Some(LoadTarget::I2(t)) => Some(t),
                _ => None,
            })?,
            T_INT_ARRAY_3D => self.read_arr3(match target {
                Some(LoadTarget::I3(t)) => Some(t),
                _ => None,
            })?,
            T_STR_ARRAY => self.read_arr1(match target {
                Some(LoadTarget::S1(t)) => Some(t),
                _ => None,
            })?,
            T_STR_ARRAY_2D => self.read_arr2(match target {
                Some(LoadTarget::S2(t)) => Some(t),
                _ => None,
            })?,
            T_STR_ARRAY_3D => self.read_arr3(match target {
                Some(LoadTarget::S3(t)) => Some(t),
                _ => None,
            })?,
            _ => return Err(file_err("データ異常")),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
