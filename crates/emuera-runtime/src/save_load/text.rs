use super::*;

// text format: reader
// ---------------------------------------------------------------------------------------------

pub(super) const FINISHER: &str = "__FINISHED";
pub(super) const EMU_SEPARATOR: &str = "__EMU_SEPARATOR__";
pub(super) const EMU_1808_START: &str = "__EMUERA_1808_STRAT__";

pub(super) fn emu_start_version(line: &str) -> Option<i32> {
    match line {
        "__EMUERA_STRAT__" => Some(1700),
        "__EMUERA_1708_STRAT__" => Some(1708),
        "__EMUERA_1729_STRAT__" => Some(1729),
        "__EMUERA_1803_STRAT__" => Some(1803),
        EMU_1808_START => Some(1808),
        _ => None,
    }
}

pub(super) struct TextReader {
    pub(super) lines: Vec<String>,
    pub(super) pos: usize,
    pub(super) emu_version: i32,
}

pub(super) type IntLists = HashMap<String, Vec<i64>>;
pub(super) type StrLists = HashMap<String, Vec<String>>;
pub(super) type Int2D = HashMap<String, Vec<Vec<i64>>>;
pub(super) type Int3D = HashMap<String, Vec<Vec<Vec<i64>>>>;

impl TextReader {
    pub(super) fn new(bytes: &[u8], _config: &Config) -> Self {
        // C# EraDataReader (`EraDataStream.cs:41` + `Config.cs:17`) always uses Shift_JIS
        // (with BOM auto-detection) regardless of `UseLanguage`.
        let text = decode_era_bytes(bytes, UseLanguage::Japanese);
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
        if lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        Self {
            lines,
            pos: 0,
            emu_version: -1,
        }
    }

    pub(super) fn next_line(&mut self) -> Option<&str> {
        let l = self.lines.get(self.pos)?;
        self.pos += 1;
        Some(l.as_str())
    }

    pub(super) fn read_string(&mut self) -> Result<String, EmueraError> {
        self.next_line()
            .map(str::to_string)
            .ok_or_else(|| file_err("読み取るべき文字列がありません"))
    }

    pub(super) fn read_i64(&mut self) -> Result<i64, EmueraError> {
        let s = self
            .next_line()
            .ok_or_else(|| file_err("読み取るべき数値がありません"))?;
        parse_i64(s).ok_or_else(|| file_err("数値として認識できません"))
    }

    pub(super) fn read_i64_array(&mut self, array: &mut [i64]) -> Result<(), EmueraError> {
        let mut i = 0usize;
        loop {
            let s = self.next_line().ok_or_else(eof_err)?;
            if s == FINISHER {
                break;
            }
            if i < array.len() {
                array[i] = parse_i64(s).ok_or_else(|| file_err("数値として認識できません"))?;
            }
            i += 1;
        }
        for v in array.iter_mut().skip(i) {
            *v = 0;
        }
        Ok(())
    }

    pub(super) fn read_str_array(&mut self, array: &mut [Option<String>]) -> Result<(), EmueraError> {
        let mut i = 0usize;
        loop {
            let s = self.next_line().ok_or_else(eof_err)?;
            if s == FINISHER {
                break;
            }
            if i < array.len() {
                array[i] = norm_str(s.to_string());
            }
            i += 1;
        }
        for v in array.iter_mut().skip(i) {
            *v = None;
        }
        Ok(())
    }

    pub(super) fn seek_emu_start(&mut self) -> bool {
        while let Some(l) = self.next_line() {
            if let Some(v) = emu_start_version(l) {
                self.emu_version = v;
                return true;
            }
        }
        false
    }

    /// `key:value` lines until the separator (`ReadStringExtended` / `ReadInt64Extended`).
    pub(super) fn read_scalars(&mut self) -> Result<Vec<(String, String)>, EmueraError> {
        let mut out = Vec::new();
        loop {
            let s = self.next_line().ok_or_else(eof_err)?;
            if s == FINISHER {
                return Err(file_err("セーブデータの形式が不正です"));
            }
            if s == EMU_SEPARATOR {
                return Ok(out);
            }
            let Some(idx) = s.find(':') else {
                return Err(file_err("セーブデータの形式が不正です"));
            };
            out.push((s[..idx].to_string(), s[idx + 1..].to_string()));
        }
    }

    pub(super) fn read_str_scalars(&mut self) -> Result<HashMap<String, String>, EmueraError> {
        let mut m = HashMap::new();
        for (k, v) in self.read_scalars()? {
            m.entry(k).or_insert(v);
        }
        Ok(m)
    }

    pub(super) fn read_int_scalars(&mut self) -> Result<HashMap<String, i64>, EmueraError> {
        let mut m = HashMap::new();
        for (k, v) in self.read_scalars()? {
            let n = parse_i64(&v).ok_or_else(|| file_err("数値として認識できません"))?;
            m.entry(k).or_insert(n);
        }
        Ok(m)
    }

    /// Generic `key / values.. / __FINISHED` groups until the separator.
    pub(super) fn read_lists(&mut self, is_int: bool) -> Result<(IntLists, StrLists), EmueraError> {
        let mut ints = IntLists::new();
        let mut strs = StrLists::new();
        loop {
            let key = self.next_line().ok_or_else(eof_err)?.to_string();
            if key == FINISHER {
                return Err(file_err("セーブデータの形式が不正です"));
            }
            if key == EMU_SEPARATOR {
                return Ok((ints, strs));
            }
            let mut iv = Vec::new();
            let mut sv = Vec::new();
            loop {
                let s = self.next_line().ok_or_else(eof_err)?;
                if s == EMU_SEPARATOR {
                    return Err(file_err("セーブデータの形式が不正です"));
                }
                if s == FINISHER {
                    break;
                }
                if is_int {
                    iv.push(parse_i64(s).ok_or_else(|| file_err("数値として認識できません"))?);
                } else {
                    sv.push(s.to_string());
                }
            }
            if is_int {
                ints.entry(key).or_insert(iv);
            } else {
                strs.entry(key).or_insert(sv);
            }
        }
    }

    pub(super) fn read_int_lists(&mut self) -> Result<IntLists, EmueraError> {
        Ok(self.read_lists(true)?.0)
    }

    pub(super) fn read_str_lists(&mut self) -> Result<StrLists, EmueraError> {
        Ok(self.read_lists(false)?.1)
    }

    pub(super) fn parse_row(s: &str) -> Result<Vec<i64>, EmueraError> {
        if s.is_empty() {
            return Ok(Vec::new());
        }
        s.split(',')
            .map(|t| {
                parse_i64(t).ok_or_else(|| file_err(format!("{t}は数値として認識できません")))
            })
            .collect()
    }

    pub(super) fn read_int_2d(&mut self) -> Result<Int2D, EmueraError> {
        let mut ret = Int2D::new();
        if self.emu_version < 1708 {
            return Ok(ret);
        }
        loop {
            let key = self.next_line().ok_or_else(eof_err)?.to_string();
            if key == FINISHER {
                return Err(file_err("セーブデータの形式が不正です"));
            }
            if key == EMU_SEPARATOR {
                return Ok(ret);
            }
            let mut rows = Vec::new();
            loop {
                let s = self.next_line().ok_or_else(eof_err)?;
                if s == EMU_SEPARATOR {
                    return Err(file_err("セーブデータの形式が不正です"));
                }
                if s == FINISHER {
                    break;
                }
                rows.push(Self::parse_row(s)?);
            }
            ret.entry(key).or_insert(rows);
        }
    }

    pub(super) fn read_str_2d(&mut self) -> Result<(), EmueraError> {
        if self.emu_version < 1708 {
            return Ok(());
        }
        let s = self.next_line().ok_or_else(eof_err)?;
        if s == FINISHER {
            Err(file_err("セーブデータの形式が不正です"))
        } else if s == EMU_SEPARATOR {
            Ok(())
        } else {
            Err(file_err("StringArray2Dのロードには対応していません"))
        }
    }

    pub(super) fn read_int_3d(&mut self) -> Result<Int3D, EmueraError> {
        let mut ret = Int3D::new();
        if self.emu_version < 1729 {
            return Ok(ret);
        }
        loop {
            let key = self.next_line().ok_or_else(eof_err)?.to_string();
            if key == FINISHER {
                return Err(file_err("セーブデータの形式が不正です"));
            }
            if key == EMU_SEPARATOR {
                return Ok(ret);
            }
            let mut planes = Vec::new();
            loop {
                let s = self.next_line().ok_or_else(eof_err)?.to_string();
                if s == EMU_SEPARATOR {
                    return Err(file_err("セーブデータの形式が不正です"));
                }
                if s == FINISHER {
                    break;
                }
                if s.contains('{') {
                    let mut rows = Vec::new();
                    loop {
                        let l = self.next_line().ok_or_else(eof_err)?;
                        if l == "}" {
                            break;
                        }
                        rows.push(Self::parse_row(l)?);
                    }
                    planes.push(rows);
                }
            }
            ret.entry(key).or_insert(planes);
        }
    }

    pub(super) fn read_str_3d(&mut self) -> Result<(), EmueraError> {
        if self.emu_version < 1729 {
            return Ok(());
        }
        let s = self.next_line().ok_or_else(eof_err)?;
        if s == FINISHER {
            Err(file_err("セーブデータの形式が不正です"))
        } else if s == EMU_SEPARATOR {
            Ok(())
        } else {
            Err(file_err("StringArray2Dのロードには対応していません"))
        }
    }
}

/// `Int64.TryParse` (culture-invariant, optional sign, surrounding whitespace allowed).
pub(super) fn parse_i64(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

// ---------------------------------------------------------------------------------------------
// text format: writer
// ---------------------------------------------------------------------------------------------

pub(super) struct TextWriter {
    pub(super) out: String,
}

impl TextWriter {
    pub(super) fn new() -> Self {
        Self { out: String::new() }
    }

    pub(super) fn line(&mut self, s: &str) {
        self.out.push_str(s);
        self.out.push_str("\r\n");
    }

    pub(super) fn string_value(&mut self, s: &str) {
        let sanitized = sanitize_text_value(s);
        self.line(&sanitized);
    }

    pub(super) fn int(&mut self, v: i64) {
        self.line(&v.to_string());
    }

    pub(super) fn int_array(&mut self, a: &[i64]) {
        let count = a.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
        for v in &a[..count] {
            self.line(&v.to_string());
        }
        self.line(FINISHER);
    }

    pub(super) fn str_array(&mut self, a: &[Option<String>]) {
        let count = a
            .iter()
            .rposition(|v| v.as_deref().is_some_and(|s| !s.is_empty()))
            .map_or(0, |i| i + 1);
        for v in &a[..count] {
            self.string_value(v.as_deref().unwrap_or(""));
        }
        self.line(FINISHER);
    }

    pub(super) fn separator(&mut self) {
        self.line(EMU_SEPARATOR);
    }

    pub(super) fn ext_int(&mut self, key: &str, v: i64) {
        if v != 0 {
            self.line(&format!("{key}:{v}"));
        }
    }

    pub(super) fn ext_str(&mut self, key: &str, v: Option<&str>) {
        if let Some(s) = v.filter(|s| !s.is_empty()) {
            let sanitized = sanitize_text_line(s);
            if !sanitized.is_empty() {
                self.line(&format!("{key}:{sanitized}"));
            }
        }
    }

    pub(super) fn ext_int_array(&mut self, key: &str, a: &[i64]) {
        let count = a.iter().rposition(|&v| v != 0).map_or(0, |i| i + 1);
        if count == 0 {
            return;
        }
        self.line(key);
        self.int_array(a);
    }

    pub(super) fn ext_str_array(&mut self, key: &str, a: &[Option<String>]) {
        if !a.iter().any(|v| v.as_deref().is_some_and(|s| !s.is_empty())) {
            return;
        }
        self.line(key);
        self.str_array(a);
    }

    pub(super) fn ext_int_2d(&mut self, key: &str, d0: usize, d1: usize, a: &[i64]) {
        if a.is_empty() {
            return;
        }
        let mut count_x = 0usize;
        let mut count_y = vec![0usize; d0];
        for x in 0..d0 {
            for y in 0..d1 {
                if a[x * d1 + y] != 0 {
                    count_x = x + 1;
                    count_y[x] = y + 1;
                }
            }
        }
        if count_x == 0 {
            return;
        }
        self.line(key);
        for x in 0..count_x {
            if count_y[x] == 0 {
                self.line("");
                continue;
            }
            let row: Vec<String> = (0..count_y[x]).map(|y| a[x * d1 + y].to_string()).collect();
            self.line(&row.join(","));
        }
        self.line(FINISHER);
    }

    pub(super) fn ext_int_3d(&mut self, key: &str, d0: usize, d1: usize, d2: usize, a: &[i64]) {
        if a.is_empty() {
            return;
        }
        let mut count_x = 0usize;
        let mut count_y = vec![0usize; d0];
        let mut count_z = vec![0usize; d0 * d1];
        for x in 0..d0 {
            for y in 0..d1 {
                for z in 0..d2 {
                    if a[(x * d1 + y) * d2 + z] != 0 {
                        count_x = x + 1;
                        count_y[x] = y + 1;
                        count_z[x * d1 + y] = z + 1;
                    }
                }
            }
        }
        if count_x == 0 {
            return;
        }
        self.line(key);
        for x in 0..count_x {
            self.line(&format!("{x}{{"));
            if count_y[x] == 0 {
                self.line("}");
                continue;
            }
            for y in 0..count_y[x] {
                let cz = count_z[x * d1 + y];
                if cz == 0 {
                    self.line("");
                    continue;
                }
                let row: Vec<String> = (0..cz)
                    .map(|z| a[(x * d1 + y) * d2 + z].to_string())
                    .collect();
                self.line(&row.join(","));
            }
            self.line("}");
        }
        self.line(FINISHER);
    }
}

// ---------------------------------------------------------------------------------------------
// text format: apply parsed extended values
// ---------------------------------------------------------------------------------------------

pub(super) fn apply_int_scalar(t: Option<LoadTarget<'_>>, v: i64) {
    if let Some(LoadTarget::Int(d)) = t {
        *d = v;
    }
}

pub(super) fn apply_str_scalar(t: Option<LoadTarget<'_>>, v: &str) {
    if let Some(LoadTarget::Str(d)) = t {
        *d = norm_str(v.to_string());
    }
}

fn sanitize_text_line(s: &str) -> String {
    s.chars().filter(|&c| c != '\r' && c != '\n').collect()
}

fn sanitize_text_value(s: &str) -> String {
    let cleaned = sanitize_text_line(s);
    if cleaned == FINISHER || cleaned == EMU_SEPARATOR || emu_start_version(&cleaned).is_some() {
        format!(" {cleaned}")
    } else {
        cleaned
    }
}

pub(super) fn apply_int_list(t: Option<LoadTarget<'_>>, src: &[i64]) {
    if let Some(LoadTarget::I1(d)) = t {
        let n = src.len().min(d.len());
        d[..n].copy_from_slice(&src[..n]);
        d[n..].fill(0);
    }
}

pub(super) fn apply_str_list(t: Option<LoadTarget<'_>>, src: &[String]) {
    if let Some(LoadTarget::S1(d)) = t {
        let n = src.len().min(d.len());
        for (dst, s) in d[..n].iter_mut().zip(&src[..n]) {
            *dst = norm_str(s.clone());
        }
        d[n..].fill(None);
    }
}

pub(super) fn apply_int_2d(t: Option<LoadTarget<'_>>, src: &[Vec<i64>]) {
    if let Some(LoadTarget::I2(arr)) = t {
        arr.clear_to_default();
        for (x, row) in src.iter().enumerate().take(arr.d0) {
            for (y, &v) in row.iter().enumerate().take(arr.d1) {
                arr.set(x, y, v);
            }
        }
    }
}

pub(super) fn apply_int_3d(t: Option<LoadTarget<'_>>, src: &[Vec<Vec<i64>>]) {
    if let Some(LoadTarget::I3(arr)) = t {
        arr.clear_to_default();
        for (x, plane) in src.iter().enumerate().take(arr.d0) {
            for (y, row) in plane.iter().enumerate().take(arr.d1) {
                for (z, &v) in row.iter().enumerate().take(arr.d2) {
                    arr.set(x, y, z, v);
                }
            }
        }
    }
}

/// Index of the user-variable group (`userDefinedSaveVarList[i]`).
pub(super) fn user_group(def: &UserDefinedVarDef) -> Option<usize> {
    match (def.is_str, def.lengths.len()) {
        (true, 1) => Some(0),
        (false, 1) => Some(1),
        (true, 2) => Some(2),
        (false, 2) => Some(3),
        (true, 3) => Some(4),
        (false, 3) => Some(5),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// text format: character / variable streams
// ---------------------------------------------------------------------------------------------

pub(super) fn text_write_chara_legacy(w: &mut TextWriter, ch: &CharacterData) {
    for s in ch.data_string.iter().take(COUNT_SAVE_CHARACTER_STRING) {
        w.string_value(s.as_deref().unwrap_or(""));
    }
    for v in ch.data_integer.iter().take(COUNT_SAVE_CHARACTER_INTEGER) {
        w.int(*v);
    }
    for a in ch.data_integer_array.iter().take(COUNT_SAVE_CHARACTER_INTEGER_ARRAY) {
        w.int_array(a);
    }
    for a in ch.data_string_array.iter().take(COUNT_SAVE_CHARACTER_STRING_ARRAY) {
        w.str_array(a);
    }
}

pub(super) fn text_read_chara_legacy(r: &mut TextReader, ch: &mut CharacterData) -> Result<(), EmueraError> {
    for s in ch.data_string.iter_mut().take(COUNT_SAVE_CHARACTER_STRING) {
        *s = norm_str(r.read_string()?);
    }
    for v in ch.data_integer.iter_mut().take(COUNT_SAVE_CHARACTER_INTEGER) {
        *v = r.read_i64()?;
    }
    for a in ch
        .data_integer_array
        .iter_mut()
        .take(COUNT_SAVE_CHARACTER_INTEGER_ARRAY)
    {
        r.read_i64_array(a)?;
    }
    for a in ch
        .data_string_array
        .iter_mut()
        .take(COUNT_SAVE_CHARACTER_STRING_ARRAY)
    {
        r.read_str_array(a)?;
    }
    Ok(())
}

pub(super) fn text_write_chara_ext(w: &mut TextWriter, ch: &CharacterData) {
    for code in ext_save_codes(true, true, 0) {
        let v = ch.data_string.get(code.slot_index()).and_then(|s| s.as_deref());
        w.ext_str(code.canonical_name(), v);
    }
    w.separator();
    for code in ext_save_codes(true, false, 0) {
        let v = ch.data_integer.get(code.slot_index()).copied().unwrap_or(0);
        w.ext_int(code.canonical_name(), v);
    }
    w.separator();
    for code in ext_save_codes(true, true, 1) {
        if let Some(a) = ch.data_string_array.get(code.slot_index()) {
            w.ext_str_array(code.canonical_name(), a);
        }
    }
    w.separator();
    for code in ext_save_codes(true, false, 1) {
        if let Some(a) = ch.data_integer_array.get(code.slot_index()) {
            w.ext_int_array(code.canonical_name(), a);
        }
    }
    w.separator();
    // StringArray2D saving is not implemented by the original either.
    w.separator();
    for code in ext_save_codes(true, false, 2) {
        if let Some(a) = ch.data_integer_array_2d.get(code.slot_index()) {
            w.ext_int_2d(code.canonical_name(), a.d0, a.d1, a.as_raw_slice());
        }
    }
    w.separator();
}

pub(super) fn text_read_chara_ext(
    r: &mut TextReader,
    ch: &mut CharacterData,
    old_1802: bool,
) -> Result<(), EmueraError> {
    let strs = r.read_str_scalars()?;
    let ints = r.read_int_scalars()?;
    let str_lists = r.read_str_lists()?;
    let int_lists = r.read_int_lists()?;
    let int_2d = if old_1802 {
        Int2D::new()
    } else {
        r.read_str_2d()?;
        r.read_int_2d()?
    };
    for code in ext_save_codes(true, true, 0) {
        if let Some(v) = strs.get(code.canonical_name()) {
            apply_str_scalar(chara_target(ch, code), v);
        }
    }
    for code in ext_save_codes(true, false, 0) {
        if let Some(v) = ints.get(code.canonical_name()) {
            apply_int_scalar(chara_target(ch, code), *v);
        }
    }
    for code in ext_save_codes(true, true, 1) {
        if let Some(v) = str_lists.get(code.canonical_name()) {
            apply_str_list(chara_target(ch, code), v);
        }
    }
    for code in ext_save_codes(true, false, 1) {
        if let Some(v) = int_lists.get(code.canonical_name()) {
            apply_int_list(chara_target(ch, code), v);
        }
    }
    for code in ext_save_codes(true, false, 2) {
        if let Some(v) = int_2d.get(code.canonical_name()) {
            apply_int_2d(chara_target(ch, code), v);
        }
    }
    Ok(())
}

/// Six sections of user-defined variables (`SaveGlobalToStream1808` / tail of `SaveToStreamExtended`).
pub(super) fn text_write_user_vars(w: &mut TextWriter, vars: &VariableData, global: bool) {
    for group in 0..6 {
        for def in &vars.user_def_defs {
            if !user_var_saved(def, global) || user_group(def) != Some(group) {
                continue;
            }
            let Some(st) = vars.user_def_storage.get(&def.name) else {
                continue;
            };
            match st {
                UserDefinedVarStorage::Str1D(a) => w.ext_str_array(&def.name, a),
                UserDefinedVarStorage::Int1D(a) => w.ext_int_array(&def.name, a),
                UserDefinedVarStorage::Int2D(a) => w.ext_int_2d(&def.name, a.d0, a.d1, a.as_raw_slice()),
                UserDefinedVarStorage::Int3D(a) => {
                    w.ext_int_3d(&def.name, a.d0, a.d1, a.d2, a.as_raw_slice());
                }
                // StringArray2D/3D saving is not implemented by the original.
                UserDefinedVarStorage::Str2D(_) | UserDefinedVarStorage::Str3D(_) => {}
            }
        }
        w.separator();
    }
}

pub(super) fn text_read_user_vars(
    r: &mut TextReader,
    vars: &mut VariableData,
    global: bool,
) -> Result<(), EmueraError> {
    let str_lists = r.read_str_lists()?;
    let int_lists = r.read_int_lists()?;
    r.read_str_2d()?;
    let int_2d = r.read_int_2d()?;
    r.read_str_3d()?;
    let int_3d = r.read_int_3d()?;
    let defs: Vec<UserDefinedVarDef> = vars
        .user_def_defs
        .iter()
        .filter(|d| user_var_saved(d, global))
        .cloned()
        .collect();
    for def in defs {
        let Some(st) = vars.user_def_storage.get_mut(&def.name) else {
            continue;
        };
        match user_group(&def) {
            Some(0) => {
                if let Some(v) = str_lists.get(&def.name) {
                    apply_str_list(Some(storage_target(st)), v);
                }
            }
            Some(1) => {
                if let Some(v) = int_lists.get(&def.name) {
                    apply_int_list(Some(storage_target(st)), v);
                }
            }
            Some(3) => {
                if let Some(v) = int_2d.get(&def.name) {
                    apply_int_2d(Some(storage_target(st)), v);
                }
            }
            Some(5) => {
                if let Some(v) = int_3d.get(&def.name) {
                    apply_int_3d(Some(storage_target(st)), v);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn text_write_vars_legacy(w: &mut TextWriter, vars: &VariableData) {
    for s in vars.data_string.iter().take(COUNT_SAVE_STRING) {
        w.string_value(s.as_deref().unwrap_or(""));
    }
    for v in vars.data_integer.iter().take(COUNT_SAVE_INTEGER) {
        w.int(*v);
    }
    for a in vars.data_integer_array.iter().take(COUNT_SAVE_INTEGER_ARRAY) {
        w.int_array(a);
    }
    for a in vars.data_string_array.iter().take(COUNT_SAVE_STRING_ARRAY) {
        w.str_array(a);
    }
}

pub(super) fn text_read_vars_legacy(r: &mut TextReader, vars: &mut VariableData) -> Result<(), EmueraError> {
    for s in vars.data_string.iter_mut().take(COUNT_SAVE_STRING) {
        *s = norm_str(r.read_string()?);
    }
    for v in vars.data_integer.iter_mut().take(COUNT_SAVE_INTEGER) {
        *v = r.read_i64()?;
    }
    for a in vars.data_integer_array.iter_mut().take(COUNT_SAVE_INTEGER_ARRAY) {
        r.read_i64_array(a)?;
    }
    for a in vars.data_string_array.iter_mut().take(COUNT_SAVE_STRING_ARRAY) {
        r.read_str_array(a)?;
    }
    Ok(())
}

pub(super) fn text_write_vars_ext(w: &mut TextWriter, vars: &VariableData) {
    for code in ext_save_codes(false, true, 0) {
        let v = vars.data_string.get(code.slot_index()).and_then(|s| s.as_deref());
        w.ext_str(code.canonical_name(), v);
    }
    w.separator();
    for code in ext_save_codes(false, false, 0) {
        let v = vars.data_integer.get(code.slot_index()).copied().unwrap_or(0);
        w.ext_int(code.canonical_name(), v);
    }
    w.separator();
    for code in ext_save_codes(false, true, 1) {
        if let Some(a) = vars.data_string_array.get(code.slot_index()) {
            w.ext_str_array(code.canonical_name(), a);
        }
    }
    w.separator();
    for code in ext_save_codes(false, false, 1) {
        if let Some(a) = vars.data_integer_array.get(code.slot_index()) {
            w.ext_int_array(code.canonical_name(), a);
        }
    }
    w.separator();
    // StringArray2D / StringArray3D saving is not implemented by the original.
    w.separator();
    for code in ext_save_codes(false, false, 2) {
        if let Some(a) = vars.data_integer_array_2d.get(code.slot_index()) {
            w.ext_int_2d(code.canonical_name(), a.d0, a.d1, a.as_raw_slice());
        }
    }
    w.separator();
    w.separator();
    for code in ext_save_codes(false, false, 3) {
        if let Some(a) = vars.data_integer_array_3d.get(code.slot_index()) {
            w.ext_int_3d(code.canonical_name(), a.d0, a.d1, a.d2, a.as_raw_slice());
        }
    }
    w.separator();
    text_write_user_vars(w, vars, false);
}

pub(super) fn text_read_vars_ext(r: &mut TextReader, vars: &mut VariableData) -> Result<(), EmueraError> {
    let strs = r.read_str_scalars()?;
    let ints = r.read_int_scalars()?;
    let str_lists = r.read_str_lists()?;
    let int_lists = r.read_int_lists()?;
    r.read_str_2d()?;
    let int_2d = r.read_int_2d()?;
    r.read_str_3d()?;
    let int_3d = r.read_int_3d()?;

    for code in ext_save_codes(false, true, 0) {
        if let Some(v) = strs.get(code.canonical_name()) {
            apply_str_scalar(builtin_target(vars, code), v);
        }
    }
    for code in ext_save_codes(false, false, 0) {
        if let Some(v) = ints.get(code.canonical_name()) {
            apply_int_scalar(builtin_target(vars, code), *v);
        }
    }
    for code in ext_save_codes(false, true, 1) {
        if let Some(v) = str_lists.get(code.canonical_name()) {
            apply_str_list(builtin_target(vars, code), v);
        }
    }
    for code in ext_save_codes(false, false, 1) {
        if let Some(v) = int_lists.get(code.canonical_name()) {
            apply_int_list(builtin_target(vars, code), v);
        }
    }
    for code in ext_save_codes(false, false, 2) {
        if let Some(v) = int_2d.get(code.canonical_name()) {
            apply_int_2d(builtin_target(vars, code), v);
        }
    }
    for code in ext_save_codes(false, false, 3) {
        if let Some(v) = int_3d.get(code.canonical_name()) {
            apply_int_3d(builtin_target(vars, code), v);
        }
    }
    if r.emu_version < 1808 {
        return Ok(());
    }
    text_read_user_vars(r, vars, false)
}
