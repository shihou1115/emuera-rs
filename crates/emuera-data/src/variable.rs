use crate::character::{CharacterArrays, CharacterData, CharacterList};
use crate::constant::{ConstantData, CsvNameTable};
use crate::em_ext::EmExtData;
use crate::game_base::GameBase;
use crate::var_code::{
    COUNT_INTEGER, COUNT_INTEGER_ARRAY_2D, COUNT_INTEGER_ARRAY_3D,
    COUNT_STRING, COUNT_STRING_ARRAY_2D, COUNT_STRING_ARRAY_3D, VariableCode,
};
use emuera_core::{EmueraError, ReplaceConfig};
use serde::{Deserialize, Serialize};

/// Default element value trait for lazily allocated multi-dimensional arrays.
pub trait ZeroDefault: Clone + Default + PartialEq + 'static {
    const ZERO_REF: &'static Self;
    fn is_zero(&self) -> bool;
}

impl ZeroDefault for i64 {
    const ZERO_REF: &'static Self = &0;

    #[inline]
    fn is_zero(&self) -> bool {
        *self == 0
    }
}

impl ZeroDefault for Option<String> {
    const ZERO_REF: &'static Self = &None;

    #[inline]
    fn is_zero(&self) -> bool {
        self.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Array2D<T> {
    pub d0: usize,
    pub d1: usize,
    data: Vec<T>,
}

impl<T: ZeroDefault> PartialEq for Array2D<T> {
    fn eq(&self, other: &Self) -> bool {
        if self.d0 != other.d0 || self.d1 != other.d1 {
            return false;
        }
        match (self.data.is_empty(), other.data.is_empty()) {
            (true, true) => true,
            (true, false) => other.data.iter().all(ZeroDefault::is_zero),
            (false, true) => self.data.iter().all(ZeroDefault::is_zero),
            (false, false) => self.data == other.data,
        }
    }
}

impl<T: ZeroDefault + Eq> Eq for Array2D<T> {}

impl<T: ZeroDefault> Array2D<T> {
    pub fn new(d0: usize, d1: usize, default_val: T) -> Self {
        let len = d0.saturating_mul(d1);
        let data = if len == 0 || default_val.is_zero() {
            Vec::new()
        } else {
            vec![default_val; len]
        };
        Self { d0, d1, data }
    }

    #[inline]
    pub fn is_allocated(&self) -> bool {
        !self.data.is_empty()
    }

    #[inline]
    pub fn as_raw_slice(&self) -> &[T] {
        &self.data
    }

    pub fn ensure_data_mut(&mut self) -> &mut [T] {
        if self.data.is_empty() {
            let len = self.d0.saturating_mul(self.d1);
            if len > 0 {
                self.data = vec![T::default(); len];
            }
        }
        &mut self.data
    }

    #[inline]
    pub fn clear_to_default(&mut self) {
        self.data = Vec::new();
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> Option<&T> {
        if x < self.d0 && y < self.d1 {
            if self.data.is_empty() {
                Some(T::ZERO_REF)
            } else {
                Some(&self.data[x * self.d1 + y])
            }
        } else {
            None
        }
    }

    #[inline]
    pub fn get_mut(&mut self, x: usize, y: usize) -> Option<&mut T> {
        if x < self.d0 && y < self.d1 {
            let idx = x * self.d1 + y;
            Some(&mut self.ensure_data_mut()[idx])
        } else {
            None
        }
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, val: T) -> bool {
        if x >= self.d0 || y >= self.d1 {
            return false;
        }
        if self.data.is_empty() && val.is_zero() {
            return true;
        }
        let idx = x * self.d1 + y;
        self.ensure_data_mut()[idx] = val;
        true
    }

    pub fn fill(&mut self, val: T) {
        if val.is_zero() {
            self.data = Vec::new();
        } else if self.d0 > 0 && self.d1 > 0 {
            if self.data.is_empty() {
                self.data = vec![val; self.d0.saturating_mul(self.d1)];
            } else {
                self.data.fill(val);
            }
        }
    }

    pub fn permute_first_dim(&mut self, perm: &[usize]) {
        if self.data.is_empty() || self.d1 == 0 {
            return;
        }
        let d1 = self.d1;
        let orig = self.data.clone();
        for (dst, &src) in perm.iter().enumerate() {
            self.data[dst * d1..(dst + 1) * d1]
                .clone_from_slice(&orig[src * d1..(src + 1) * d1]);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Array3D<T> {
    pub d0: usize,
    pub d1: usize,
    pub d2: usize,
    data: Vec<T>,
}

impl<T: ZeroDefault> PartialEq for Array3D<T> {
    fn eq(&self, other: &Self) -> bool {
        if self.d0 != other.d0 || self.d1 != other.d1 || self.d2 != other.d2 {
            return false;
        }
        match (self.data.is_empty(), other.data.is_empty()) {
            (true, true) => true,
            (true, false) => other.data.iter().all(ZeroDefault::is_zero),
            (false, true) => self.data.iter().all(ZeroDefault::is_zero),
            (false, false) => self.data == other.data,
        }
    }
}

impl<T: ZeroDefault + Eq> Eq for Array3D<T> {}

impl<T: ZeroDefault> Array3D<T> {
    pub fn new(d0: usize, d1: usize, d2: usize, default_val: T) -> Self {
        let len = d0.saturating_mul(d1).saturating_mul(d2);
        let data = if len == 0 || default_val.is_zero() {
            Vec::new()
        } else {
            vec![default_val; len]
        };
        Self { d0, d1, d2, data }
    }

    #[inline]
    pub fn is_allocated(&self) -> bool {
        !self.data.is_empty()
    }

    #[inline]
    pub fn as_raw_slice(&self) -> &[T] {
        &self.data
    }

    pub fn ensure_data_mut(&mut self) -> &mut [T] {
        if self.data.is_empty() {
            let len = self.d0.saturating_mul(self.d1).saturating_mul(self.d2);
            if len > 0 {
                self.data = vec![T::default(); len];
            }
        }
        &mut self.data
    }

    #[inline]
    pub fn clear_to_default(&mut self) {
        self.data = Vec::new();
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> Option<&T> {
        if x < self.d0 && y < self.d1 && z < self.d2 {
            if self.data.is_empty() {
                Some(T::ZERO_REF)
            } else {
                Some(&self.data[(x * self.d1 + y) * self.d2 + z])
            }
        } else {
            None
        }
    }

    #[inline]
    pub fn get_mut(&mut self, x: usize, y: usize, z: usize) -> Option<&mut T> {
        if x < self.d0 && y < self.d1 && z < self.d2 {
            let idx = (x * self.d1 + y) * self.d2 + z;
            Some(&mut self.ensure_data_mut()[idx])
        } else {
            None
        }
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, z: usize, val: T) -> bool {
        if x >= self.d0 || y >= self.d1 || z >= self.d2 {
            return false;
        }
        if self.data.is_empty() && val.is_zero() {
            return true;
        }
        let idx = (x * self.d1 + y) * self.d2 + z;
        self.ensure_data_mut()[idx] = val;
        true
    }

    pub fn fill(&mut self, val: T) {
        if val.is_zero() {
            self.data = Vec::new();
        } else if self.d0 > 0 && self.d1 > 0 && self.d2 > 0 {
            if self.data.is_empty() {
                self.data = vec![val; self.d0.saturating_mul(self.d1).saturating_mul(self.d2)];
            } else {
                self.data.fill(val);
            }
        }
    }

    pub fn permute_first_dim(&mut self, perm: &[usize]) {
        let stride = self.d1 * self.d2;
        if self.data.is_empty() || stride == 0 {
            return;
        }
        let orig = self.data.clone();
        for (dst, &src) in perm.iter().enumerate() {
            self.data[dst * stride..(dst + 1) * stride]
                .clone_from_slice(&orig[src * stride..(src + 1) * stride]);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UserDefScope {
    Global,
    Static,
    PrivateDynamic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDefinedVarDef {
    pub name: String,
    pub is_str: bool,
    pub is_savedata: bool,
    pub is_global: bool,
    pub is_const: bool,
    pub is_ref: bool,
    pub chara_data: bool,
    pub scope: UserDefScope,
    pub lengths: Vec<usize>,
    pub default_int: Vec<i64>,
    pub default_str: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserDefinedVarStorage {
    Int1D(Vec<i64>),
    Int2D(Array2D<i64>),
    Int3D(Array3D<i64>),
    Str1D(Vec<Option<String>>),
    Str2D(Array2D<Option<String>>),
    Str3D(Array3D<Option<String>>),
}

impl UserDefinedVarStorage {
    pub fn from_def(def: &UserDefinedVarDef) -> Self {
        Self::from(def)
    }
}

impl From<&UserDefinedVarDef> for UserDefinedVarStorage {
    fn from(def: &UserDefinedVarDef) -> Self {
        match (def.is_str, def.lengths.as_slice()) {
            (false, [d0]) => {
                let mut v = vec![0i64; *d0];
                for (dst, src) in v.iter_mut().zip(&def.default_int) {
                    *dst = *src;
                }
                Self::Int1D(v)
            }
            (false, [d0, d1]) => Self::Int2D(Array2D::new(*d0, *d1, 0)),
            (false, [d0, d1, d2]) => Self::Int3D(Array3D::new(*d0, *d1, *d2, 0)),
            (true, [d0]) => {
                let mut v = vec![None; *d0];
                for (dst, src) in v.iter_mut().zip(&def.default_str) {
                    *dst = Some(src.clone());
                }
                Self::Str1D(v)
            }
            (true, [d0, d1]) => Self::Str2D(Array2D::new(*d0, *d1, None)),
            (true, [d0, d1, d2]) => Self::Str3D(Array3D::new(*d0, *d1, *d2, None)),
            (false, _) => Self::Int1D(Vec::new()),
            (true, _) => Self::Str1D(Vec::new()),
        }
    }
}

/// Only the declared initializer is retained until an array is actually needed.
#[derive(Debug, Clone)]
enum InitialRow {
    Integer(usize, Vec<i64>),
    String(usize, Vec<String>),
}

impl InitialRow {
    fn materialize(&self) -> UserDefinedVarStorage {
        match self {
            Self::Integer(len, prefix) => {
                let mut values = vec![0; *len];
                let n = prefix.len().min(*len);
                values[..n].copy_from_slice(&prefix[..n]);
                UserDefinedVarStorage::Int1D(values)
            }
            Self::String(len, prefix) => {
                let mut values = vec![None; *len];
                for (dst, src) in values.iter_mut().zip(prefix) {
                    *dst = Some(src.clone());
                }
                UserDefinedVarStorage::Str1D(values)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct UserStorageSlot {
    initial: Option<InitialRow>,
    value: std::sync::OnceLock<UserDefinedVarStorage>,
}

impl From<&UserDefinedVarDef> for UserStorageSlot {
    fn from(def: &UserDefinedVarDef) -> Self {
        if let [len] = def.lengths.as_slice() {
            let row = if def.is_str {
                InitialRow::String(*len, def.default_str.clone())
            } else {
                InitialRow::Integer(*len, def.default_int.clone())
            };
            Self { initial: Some(row), value: Default::default() }
        } else {
            Self { initial: None, value: UserDefinedVarStorage::from(def).into() }
        }
    }
}

impl UserStorageSlot {
    fn value_mut(&mut self) -> Option<&mut UserDefinedVarStorage> {
        self.value();
        self.initial = None;
        self.value.get_mut()
    }

    fn value(&self) -> &UserDefinedVarStorage {
        self.value.get_or_init(|| self.initial.as_ref().expect("pending row").materialize())
    }
}

impl Serialize for UserStorageSlot {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for UserStorageSlot {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self { initial: None, value: UserDefinedVarStorage::deserialize(deserializer)?.into() })
    }
}

#[derive(Debug, Clone, Default)]
pub struct UserVarStore {
    // Keep the original name-map traversal order for debugger and script enumeration.
    names: rustc_hash::FxHashMap<String, usize>,
    slots: Vec<(Box<str>, UserStorageSlot)>,
}

impl UserVarStore {
    fn put(&mut self, key: String, value: UserStorageSlot) {
        if let Some(&index) = self.names.get(&key) {
            self.slots[index].1 = value;
        } else {
            let index = self.slots.len();
            self.slots.push((key.as_str().into(), value));
            self.names.insert(key, index);
        }
    }

    pub fn insert_definition(&mut self, def: &UserDefinedVarDef) {
        self.put(def.name.clone(), UserStorageSlot::from(def));
    }

    pub fn insert(&mut self, key: String, value: UserDefinedVarStorage) {
        self.put(key, UserStorageSlot { initial: None, value: value.into() });
    }

    pub fn get(&self, key: &str) -> Option<&UserDefinedVarStorage> {
        Some(self.slots[*self.names.get(key)?].1.value())
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut UserDefinedVarStorage> {
        self.slots[*self.names.get(key)?].1.value_mut()
    }

    fn index(&self, slot: u32, name: &str) -> Option<usize> {
        let index = slot as usize;
        if self.slots.get(index).is_some_and(|(key, _)| emuera_core::same_name(key, name)) {
            Some(index)
        } else {
            self.names.get(name).copied()
        }
    }

    pub fn get_slot(&self, slot: u32, name: &str) -> Option<&UserDefinedVarStorage> {
        Some(self.slots[self.index(slot, name)?].1.value())
    }

    pub fn get_slot_mut(&mut self, slot: u32, name: &str) -> Option<&mut UserDefinedVarStorage> {
        let index = self.index(slot, name)?;
        self.slots[index].1.value_mut()
    }

    pub fn untouched_default_len(&self, index: u32, key: &str, string: bool) -> Option<usize> {
        Self::untouched_len(&self.slots[self.index(index, key)?].1, string)
    }

    fn untouched_len(slot: &UserStorageSlot, string: bool) -> Option<usize> {
        if slot.value.get().is_some() {
            return None;
        }
        match slot.initial.as_ref()? {
            InitialRow::Integer(n, values) if !string && values.is_empty() => Some(*n),
            InitialRow::String(n, values) if string && values.is_empty() => Some(*n),
            _ => None,
        }
    }

    /// For a read: `Err(len)` while the variable is still an all-default row of the requested
    /// type (what `untouched_default_len` reports), otherwise its storage (as `get_slot`), with
    /// one name lookup for both.
    pub fn read_slot(&self, slot: u32, name: &str, string: bool) -> Option<Result<&UserDefinedVarStorage, usize>> {
        let slot = &self.slots[self.index(slot, name)?].1;
        Some(match Self::untouched_len(slot, string) {
            Some(len) => Err(len),
            None => Ok(slot.value()),
        })
    }
}

impl std::ops::Index<&str> for UserVarStore {
    type Output = UserDefinedVarStorage;

    fn index(&self, key: &str) -> &Self::Output {
        self.slots[self.names[key]].1.value()
    }
}

pub struct UserVarIter<'a> {
    names: std::collections::hash_map::Iter<'a, String, usize>,
    slots: &'a [(Box<str>, UserStorageSlot)],
}

impl<'a> Iterator for UserVarIter<'a> {
    type Item = (&'a String, &'a UserDefinedVarStorage);

    fn next(&mut self) -> Option<Self::Item> {
        self.names.next().map(|(name, &slot)| (name, self.slots[slot].1.value()))
    }
}

impl<'a> IntoIterator for &'a UserVarStore {
    type Item = (&'a String, &'a UserDefinedVarStorage);
    type IntoIter = UserVarIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        UserVarIter { names: self.names.iter(), slots: &self.slots }
    }
}

impl Serialize for UserVarStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self)
    }
}

impl<'de> Deserialize<'de> for UserVarStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = indexmap::IndexMap::<String, UserStorageSlot>::deserialize(deserializer)?;
        let mut store = Self::default();
        for (key, value) in entries {
            store.put(key, value);
        }
        Ok(store)
    }
}

#[derive(Debug, Clone)]
pub struct LlmCharaExposure {
    pub ignore_case: bool,
    pub allowed_vars: Vec<(String, String)>,
}

/// `LOCAL` / `ARG` (and string) storage keyed by `(variable code, function key)`.
///
/// Every `LOCAL:n` access looks its array up here, so lookups take the function key as a
/// borrowed `&str` (a flat `(VariableCode, String)` key forced building a `String` per access).
type NamedRows<T> = indexmap::IndexMap<String, Vec<T>, rustc_hash::FxBuildHasher>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocalStore<T> {
    rows: rustc_hash::FxHashMap<VariableCode, NamedRows<T>>,
    // Maps linked function slots to row indices. The name-keyed rows are the save format.
    #[serde(skip)]
    links: rustc_hash::FxHashMap<(VariableCode, u32), usize>,
}

impl<T: PartialEq> PartialEq for LocalStore<T> {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}

impl<T> Default for LocalStore<T> {
    fn default() -> Self {
        Self { rows: Default::default(), links: Default::default() }
    }
}

impl<T> LocalStore<T> {
    pub fn get<K: AsRef<str>>(&self, key: &(VariableCode, K)) -> Option<&Vec<T>> {
        self.rows.get(&key.0)?.get(key.1.as_ref())
    }

    pub fn get_mut<K: AsRef<str>>(&mut self, key: &(VariableCode, K)) -> Option<&mut Vec<T>> {
        self.rows.get_mut(&key.0)?.get_mut(key.1.as_ref())
    }

    pub fn insert<K: Into<String>>(&mut self, key: (VariableCode, K), value: Vec<T>) {
        self.rows.entry(key.0).or_default().insert(key.1.into(), value);
    }

    pub fn insert_linked(&mut self, code: VariableCode, name: &str, slot: u32, value: Vec<T>) {
        let (index, _) = self.rows.entry(code).or_default().insert_full(name.to_owned(), value);
        self.links.insert((code, slot), index);
    }

    pub fn get_or_insert_with<K: AsRef<str>>(
        &mut self, key: &(VariableCode, K), make: impl FnOnce() -> Vec<T>,
    ) -> &mut Vec<T> {
        self.row_mut(key.0, key.1.as_ref(), u32::MAX, make)
    }

    fn row_index(rows: &NamedRows<T>, name: &str, linked: Option<&usize>) -> Option<usize> {
        if let Some(&i) = linked
            && rows.get_index(i).is_some_and(|(key, _)| key == name)
        {
            return Some(i);
        }
        rows.get_index_of(name)
    }

    pub fn row(&self, code: VariableCode, name: &str, slot: u32) -> Option<&Vec<T>> {
        let rows = self.rows.get(&code)?;
        let i = Self::row_index(rows, name, self.links.get(&(code, slot)))?;
        rows.get_index(i).map(|(_, v)| v)
    }

    /// Look up a writable row without creating one for a failed bounds check.
    pub fn existing_row_mut(&mut self, code: VariableCode, name: &str, slot: u32) -> Option<&mut [T]> {
        let rows = self.rows.get_mut(&code)?;
        let i = Self::row_index(rows, name, self.links.get(&(code, slot)))?;
        rows.get_index_mut(i).map(|(_, v)| v.as_mut_slice())
    }

    pub fn row_mut(
        &mut self, code: VariableCode, name: &str, slot: u32, make: impl FnOnce() -> Vec<T>,
    ) -> &mut Vec<T> {
        let rows = self.rows.entry(code).or_default();
        let index = Self::row_index(rows, name, self.links.get(&(code, slot)));
        let i = index.unwrap_or_else(|| rows.insert_full(name.to_owned(), make()).0);
        if slot != u32::MAX {
            self.links.insert((code, slot), i);
        }
        rows.get_index_mut(i).expect("row inserted").1
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Vec<T>> {
        self.rows.values_mut().flat_map(|by_name| by_name.values_mut())
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.links.clear();
    }
}

/// Complete game variable state (`VariableData.cs`) without global static references.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariableData {
    pub game_base: GameBase,
    pub data_integer: Vec<i64>,
    pub data_string: Vec<Option<String>>,
    pub data_integer_array: CharacterArrays<Vec<i64>>,
    pub data_string_array: CharacterArrays<Vec<Option<String>>>,
    pub data_integer_array_2d: Vec<Array2D<i64>>,
    pub data_string_array_2d: Vec<Array2D<Option<String>>>,
    pub data_integer_array_3d: Vec<Array3D<i64>>,
    pub data_string_array_3d: Vec<Array3D<Option<String>>>,

    /// Function-scoped `LOCAL` / `LOCALS` / `ARG` / `ARGS` storage keyed by `(VariableCode, function_sub_key)`.
    pub local_ints: LocalStore<i64>,
    pub local_strs: LocalStore<Option<String>>,

    pub user_def_defs: Vec<UserDefinedVarDef>,
    pub user_def_storage: UserVarStore,
    pub user_def_chara_defs: Vec<UserDefinedVarDef>,

    pub characters: CharacterList,
    pub last_load_version: i64,
    pub last_load_no: i64,
    pub last_load_text: String,
    /// Exposure declared by the loaded script header.
    #[serde(skip)]
    pub llm_chara_exposure: Option<LlmCharaExposure>,
    /// Runtime storage for extension variables.
    #[serde(default)]
    pub em_ext: EmExtData,
}

impl VariableData {
    pub fn new(game_base: GameBase, constant: &ConstantData, replace: &ReplaceConfig) -> Self {
        let data_integer = vec![0i64; COUNT_INTEGER];
        let data_string = vec![None; COUNT_STRING];

        let data_integer_array = CharacterArrays::default_1d(&constant.variable_int_array_length);
        let data_string_array = CharacterArrays::default_1d(&constant.variable_str_array_length);

        let mut data_integer_array_2d = Vec::with_capacity(COUNT_INTEGER_ARRAY_2D);
        for &(d0, d1) in &constant.variable_int_array_2d_length {
            data_integer_array_2d.push(Array2D::new(d0, d1, 0));
        }
        let mut data_string_array_2d = Vec::with_capacity(COUNT_STRING_ARRAY_2D);
        for &(d0, d1) in &constant.variable_str_array_2d_length {
            data_string_array_2d.push(Array2D::new(d0, d1, None));
        }

        let mut data_integer_array_3d = Vec::with_capacity(COUNT_INTEGER_ARRAY_3D);
        for &(d0, d1, d2) in &constant.variable_int_array_3d_length {
            data_integer_array_3d.push(Array3D::new(d0, d1, d2, 0));
        }
        let mut data_string_array_3d = Vec::with_capacity(COUNT_STRING_ARRAY_3D);
        for &(d0, d1, d2) in &constant.variable_str_array_3d_length {
            data_string_array_3d.push(Array3D::new(d0, d1, d2, None));
        }

        let mut data = Self {
            em_ext: EmExtData::default(),
            game_base,
            data_integer,
            data_string,
            data_integer_array,
            data_string_array,
            data_integer_array_2d,
            data_string_array_2d,
            data_integer_array_3d,
            data_string_array_3d,
            local_ints: Default::default(),
            local_strs: Default::default(),
            user_def_defs: Vec::new(),
            user_def_storage: Default::default(),
            user_def_chara_defs: Vec::new(),
            characters: CharacterList::default(),
            last_load_version: -1,
            last_load_no: -1,
            last_load_text: String::new(),
            llm_chara_exposure: None,
        };
        data.reset_to_default(constant, replace);
        data
    }

    /// Mirrors `VariableData.SetDefaultValue`: resets everything except `GLOBAL`/`GLOBALS`/locals.
    pub fn reset_to_default(&mut self, constant: &ConstantData, replace: &ReplaceConfig) {
        self.data_integer.fill(0);
        let global_slot = VariableCode::GLOBAL.slot_index();
        let itemprice_slot = VariableCode::ITEMPRICE.slot_index();
        for i in 0..self.data_integer_array.len() {
            if i == global_slot {
                continue;
            }
            if i == itemprice_slot {
                let arr = &mut self.data_integer_array[i];
                let n = arr.len().min(constant.item_price.len());
                arr[..n].copy_from_slice(&constant.item_price[..n]);
                arr[n..].fill(0);
            } else {
                self.data_integer_array.reset_default(i);
            }
        }

        self.data_string.fill(None);
        let globals_slot = VariableCode::GLOBALS.slot_index();
        let str_slot = VariableCode::STR.slot_index();
        let str_csv = constant.csv_name_list(CsvNameTable::Str);
        for i in 0..self.data_string_array.len() {
            if i == globals_slot {
                continue;
            }
            if i == str_slot {
                let arr = &mut self.data_string_array[i];
                let n = arr.len().min(str_csv.len());
                arr[..n].clone_from_slice(&str_csv[..n]);
            } else {
                self.data_string_array.reset_default(i);
            }
        }

        for arr2d in &mut self.data_integer_array_2d {
            arr2d.fill(0);
        }
        for arr2d in &mut self.data_string_array_2d {
            arr2d.fill(None);
        }
        for arr3d in &mut self.data_integer_array_3d {
            arr3d.fill(0);
        }
        for arr3d in &mut self.data_string_array_3d {
            arr3d.fill(None);
        }

        let palamlv = &mut self.data_integer_array[VariableCode::PALAMLV.slot_index()];
        let n_palam = palamlv.len().min(replace.palam_lv_def.len());
        palamlv[..n_palam].copy_from_slice(&replace.palam_lv_def[..n_palam]);

        let explv = &mut self.data_integer_array[VariableCode::EXPLV.slot_index()];
        let n_exp = explv.len().min(replace.exp_lv_def.len());
        explv[..n_exp].copy_from_slice(&replace.exp_lv_def[..n_exp]);

        if let Some(slot) = self.data_integer_array[VariableCode::ASSI.slot_index()].first_mut() {
            *slot = -1;
        }
        if let Some(slot) = self.data_integer_array[VariableCode::TARGET.slot_index()].first_mut() {
            *slot = 1;
        }
        if let Some(slot) = self.data_integer_array[VariableCode::PBAND.slot_index()].first_mut() {
            *slot = replace.pband_def;
        }
        if let Some(slot) = self.data_integer_array[VariableCode::EJAC.slot_index()].first_mut() {
            *slot = 10000;
        }

        self.last_load_version = -1;
        self.last_load_no = -1;
        self.last_load_text.clear();
    }

    /// Resets global variables and removes persistent extension variables.
    pub fn reset_global_with_ext(&mut self, constant: &ConstantData) {
        self.reset_global();
        self.em_ext.remove_global_and_static(&constant.var_ext);
    }

    pub fn reset_global(&mut self) {
        self.data_integer_array[VariableCode::GLOBAL.slot_index()].fill(0);
        self.data_string_array[VariableCode::GLOBALS.slot_index()].fill(None);
        for def in &self.user_def_defs {
            if def.is_global {
                self.user_def_storage
                    .insert_definition(def);
            }
        }
    }

    pub fn reset_local(&mut self) {
        for v in self.local_ints.values_mut() {
            v.fill(0);
        }
        for v in self.local_strs.values_mut() {
            v.fill(None);
        }
        for def in &self.user_def_defs {
            if def.scope == UserDefScope::Static {
                self.user_def_storage
                    .insert_definition(def);
            }
        }
    }

    pub fn clear_local(&mut self) {
        self.local_ints.clear();
        self.local_strs.clear();
    }

    pub fn add_character_from_template(
        &mut self,
        no: i64,
        constant: &ConstantData,
        replace: &ReplaceConfig,
    ) -> Result<usize, EmueraError> {
        let tmpl = constant.get_character_template(no).ok_or_else(|| {
            EmueraError::code(format!("定義されていないキャラ番号{no}が参照されました"))
        })?;
        Ok(self.push_template(tmpl, constant, replace))
    }

    pub fn int_1d(&self, code: VariableCode) -> &[i64] {
        &self.data_integer_array[code.slot_index()]
    }

    pub fn int_1d_mut(&mut self, code: VariableCode) -> &mut [i64] {
        &mut self.data_integer_array[code.slot_index()]
    }

    pub fn str_1d(&self, code: VariableCode) -> &[Option<String>] {
        &self.data_string_array[code.slot_index()]
    }

    pub fn str_1d_mut(&mut self, code: VariableCode) -> &mut [Option<String>] {
        &mut self.data_string_array[code.slot_index()]
    }
}

/// Which character table `PRINT_ABL` / `PRINT_TALENT` / `PRINT_MARK` / `PRINT_EXP` formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterPrintKind {
    Abl,
    Talent,
    Mark,
    Exp,
}

fn fill_zero(arr: &mut [i64]) {
    arr.fill(0);
}

fn chara_index(target: i64, len: usize) -> Result<usize, EmueraError> {
    if target < 0 || (target as usize) >= len {
        return Err(EmueraError::code("存在しない登録キャラクタを参照しようとしました"));
    }
    Ok(target as usize)
}

/// Scalar accessors (`VariableEvaluator` system-variable properties).
impl VariableData {
    fn int0(&self, code: VariableCode) -> i64 {
        self.data_integer_array[code.slot_index()]
            .first()
            .copied()
            .unwrap_or(0)
    }

    fn set_int0(&mut self, code: VariableCode, v: i64) {
        if let Some(s) = self.data_integer_array[code.slot_index()].first_mut() {
            *s = v;
        }
    }

    pub fn result(&self) -> i64 {
        self.int0(VariableCode::RESULT)
    }

    pub fn set_result(&mut self, v: i64) {
        self.set_int0(VariableCode::RESULT, v);
    }

    /// `SetResultX`: writes `values` into `RESULT:0..`, stopping at the array end.
    pub fn set_result_x(&mut self, values: &[i64]) {
        let arr = &mut self.data_integer_array[VariableCode::RESULT.slot_index()];
        for (dst, src) in arr.iter_mut().zip(values) {
            *dst = *src;
        }
    }

    pub fn results(&self) -> &str {
        self.data_string_array[VariableCode::RESULTS.slot_index()]
            .first()
            .and_then(|s| s.as_deref())
            .unwrap_or("")
    }

    /// Writes `values` into `RESULTS:0..`, stopping at the array end (EM+EE ENUM* / REGEXPMATCH).
    pub fn set_results_x(&mut self, values: &[String]) {
        let arr = &mut self.data_string_array[VariableCode::RESULTS.slot_index()];
        for (dst, src) in arr.iter_mut().zip(values) {
            *dst = Some(src.clone());
        }
    }

    pub fn set_results(&mut self, s: impl Into<String>) {
        self.set_results_at(0, s);
    }

    pub fn set_results_at(&mut self, index: usize, s: impl Into<String>) {
        if let Some(slot) = self.data_string_array[VariableCode::RESULTS.slot_index()].get_mut(index) {
            *slot = Some(s.into());
        }
    }

    pub fn target(&self) -> i64 {
        self.int0(VariableCode::TARGET)
    }

    pub fn set_target(&mut self, v: i64) {
        self.set_int0(VariableCode::TARGET, v);
    }

    pub fn master(&self) -> i64 {
        self.int0(VariableCode::MASTER)
    }

    pub fn set_master(&mut self, v: i64) {
        self.set_int0(VariableCode::MASTER, v);
    }

    pub fn assi(&self) -> i64 {
        self.int0(VariableCode::ASSI)
    }

    pub fn set_assi(&mut self, v: i64) {
        self.set_int0(VariableCode::ASSI, v);
    }

    pub fn nextcom(&self) -> i64 {
        self.int0(VariableCode::NEXTCOM)
    }

    pub fn set_nextcom(&mut self, v: i64) {
        self.set_int0(VariableCode::NEXTCOM, v);
    }

    pub fn prevcom(&self) -> i64 {
        self.int0(VariableCode::PREVCOM)
    }

    pub fn set_prevcom(&mut self, v: i64) {
        self.set_int0(VariableCode::PREVCOM, v);
    }

    pub fn selectcom(&self) -> i64 {
        self.int0(VariableCode::SELECTCOM)
    }

    pub fn set_selectcom(&mut self, v: i64) {
        self.set_int0(VariableCode::SELECTCOM, v);
    }

    pub fn count(&self) -> i64 {
        self.int0(VariableCode::COUNT)
    }

    pub fn set_count(&mut self, v: i64) {
        self.set_int0(VariableCode::COUNT, v);
    }

    pub fn savedata_text(&self) -> &str {
        self.data_string[VariableCode::SAVEDATA_TEXT.slot_index()]
            .as_deref()
            .unwrap_or("")
    }

    pub fn set_savedata_text(&mut self, s: impl Into<String>) {
        self.data_string[VariableCode::SAVEDATA_TEXT.slot_index()] = Some(s.into());
    }

    pub fn money(&self) -> i64 {
        self.int0(VariableCode::MONEY)
    }

    pub fn set_money(&mut self, v: i64) {
        self.set_int0(VariableCode::MONEY, v);
    }

    pub fn set_bought(&mut self, v: i64) {
        self.set_int0(VariableCode::BOUGHT, v);
    }

    pub fn set_assiplay(&mut self, v: i64) {
        self.set_int0(VariableCode::ASSIPLAY, v);
    }

    pub fn player(&self) -> i64 {
        self.int0(VariableCode::PLAYER)
    }

    pub fn set_player(&mut self, v: i64) {
        self.set_int0(VariableCode::PLAYER, v);
    }
}

/// Character list operations (`VariableEvaluator.cs` 1030-1230).
impl VariableData {
    fn push_template(
        &mut self,
        tmpl: &crate::constant::CharacterTemplate,
        constant: &ConstantData,
        replace: &ReplaceConfig,
    ) -> usize {
        let chara = CharacterData::from_shared_template(
            tmpl, constant, replace, &self.user_def_chara_defs, self.characters.last(),
        );
        self.characters.push(chara);
        self.characters.len() - 1
    }

    pub fn add_character_use_sp(
        &mut self,
        no: i64,
        is_sp: bool,
        constant: &ConstantData,
        replace: &ReplaceConfig,
        compati_sp: bool,
    ) -> Result<usize, EmueraError> {
        let tmpl = constant
            .get_character_template_use_sp(no, is_sp, compati_sp)
            .ok_or_else(|| EmueraError::code("定義していないキャラクタを作成しようとしました"))?;
        Ok(self.push_template(tmpl, constant, replace))
    }

    /// Falls back to the pseudo character when `csv_no` is undefined (as the original does).
    pub fn add_character_from_csv_no(
        &mut self,
        csv_no: i64,
        constant: &ConstantData,
        replace: &ReplaceConfig,
    ) -> usize {
        let pseudo = crate::constant::CharacterTemplate::new(0);
        let tmpl = constant
            .get_character_template_from_csv_no(csv_no)
            .unwrap_or(&pseudo);
        self.push_template(tmpl, constant, replace)
    }

    pub fn add_pseudo_character(&mut self, constant: &ConstantData, replace: &ReplaceConfig) -> usize {
        let pseudo = crate::constant::CharacterTemplate::new(0);
        self.push_template(&pseudo, constant, replace)
    }

    pub fn del_character(&mut self, idx: i64) -> Result<(), EmueraError> {
        if idx < 0 || (idx as usize) >= self.characters.len() {
            return Err(EmueraError::code(format!(
                "存在しない登録キャラクタ({idx})を削除しようとしました"
            )));
        }
        self.characters.remove(idx as usize);
        Ok(())
    }

    /// Deletes several characters at once; rejects out-of-range and duplicate indices.
    pub fn del_characters(&mut self, list: &[i64]) -> Result<(), EmueraError> {
        let mut del: Vec<usize> = Vec::with_capacity(list.len());
        for &no in list {
            if no < 0 || (no as usize) >= self.characters.len() {
                return Err(EmueraError::code(format!(
                    "存在しない登録キャラクタ({no})を削除しようとしました"
                )));
            }
            if del.contains(&(no as usize)) {
                return Err(EmueraError::code(format!(
                    "同一の登録キャラクタ番号({no})が複数回指定されました"
                )));
            }
            del.push(no as usize);
        }
        del.sort_unstable_by(|a, b| b.cmp(a));
        for i in del {
            self.characters.remove(i);
        }
        Ok(())
    }

    pub fn del_all_characters(&mut self) {
        self.characters.clear();
    }

    /// `PickUpChara`: keeps only the listed characters (in order) and remaps MASTER/TARGET/ASSI.
    pub fn pickup_chara(&mut self, list: &[i64]) -> Result<(), EmueraError> {
        let old_target = self.target();
        let old_assi = self.assi();
        let old_master = self.master();
        self.set_target(-1);
        self.set_assi(-1);
        self.set_master(-1);
        let mut pick: Vec<i64> = Vec::new();
        for &n in list {
            if n >= 0 && !pick.contains(&n) {
                pick.push(n);
            }
        }
        for i in 0..pick.len() {
            let ii = i as i64;
            if ii != pick[i] {
                self.swap_chara(pick[i], ii)?;
                if let Some(pos) = pick.iter().position(|&p| p == ii)
                    && pos > i
                {
                    pick[pos] = pick[i];
                }
            }
            if self.target() < 0 && pick[i] == old_target {
                self.set_target(ii);
            }
            if self.assi() < 0 && pick[i] == old_assi {
                self.set_assi(ii);
            }
            if self.master() < 0 && pick[i] == old_master {
                self.set_master(ii);
            }
        }
        self.characters.truncate(pick.len());
        Ok(())
    }

    pub fn swap_chara(&mut self, x: i64, y: i64) -> Result<(), EmueraError> {
        let len = self.characters.len() as i64;
        if x < 0 || x >= len || y < 0 || y >= len {
            return Err(EmueraError::code("存在しない登録キャラクタを入れ替えようとしました"));
        }
        if x != y {
            self.characters.swap(x as usize, y as usize);
        }
        Ok(())
    }

    pub fn copy_chara(&mut self, x: i64, y: i64) -> Result<(), EmueraError> {
        let len = self.characters.len() as i64;
        if x < 0 || x >= len {
            return Err(EmueraError::code("コピー元のキャラクタが存在しません"));
        }
        if y < 0 || y >= len {
            return Err(EmueraError::code("コピー先のキャラクタが存在しません"));
        }
        let src = self.characters[x as usize].deep_clone();
        self.characters[y as usize] = src;
        Ok(())
    }

    pub fn add_copy_chara(
        &mut self,
        x: i64,
        constant: &ConstantData,
        replace: &ReplaceConfig,
    ) -> Result<usize, EmueraError> {
        if x < 0 || (x as usize) >= self.characters.len() {
            return Err(EmueraError::code("コピー元のキャラクタが存在しません"));
        }
        let src = self.characters[x as usize].deep_clone();
        let idx = self.add_pseudo_character(constant, replace);
        self.characters[idx] = src;
        Ok(idx)
    }
}

/// System-state updates and formatters (`VariableEvaluator.cs` 1230-1740).
impl VariableData {
    /// `ResetData`: local vars, defaults (except GLOBAL), and the character list.
    pub fn reset_data(&mut self, constant: &ConstantData, replace: &ReplaceConfig) {
        self.em_ext.remove_non_persistent_on_reset_data(&constant.var_ext);
        self.reset_local();
        self.reset_to_default(constant, replace);
        self.characters.clear();
    }

    /// `setDefaultStain(chara)`.
    pub fn set_default_stain_chara(chara: &mut CharacterData, replace: &ReplaceConfig) {
        let arr = &mut chara.data_integer_array[VariableCode::STAIN.slot_index()];
        let def = &replace.stain_default;
        for (i, slot) in arr.iter_mut().enumerate() {
            *slot = def.get(i).copied().unwrap_or(0);
        }
    }

    pub fn set_default_stain(&mut self, idx: usize, replace: &ReplaceConfig) -> Result<(), EmueraError> {
        let chara = self
            .characters
            .get_mut(idx)
            .ok_or_else(|| EmueraError::code("存在しないキャラクターを参照しようとしました"))?;
        Self::set_default_stain_chara(chara, replace);
        Ok(())
    }

    pub fn update_in_begin_train(&mut self, replace: &ReplaceConfig) {
        self.set_assiplay(0);
        self.set_prevcom(-1);
        self.set_nextcom(-1);
        fill_zero(&mut self.data_integer_array[VariableCode::TFLAG.slot_index()]);
        self.data_string_array[VariableCode::TSTR.slot_index()].fill(Some(String::new()));
        for chara in &mut self.characters {
            for code in [VariableCode::GOTJUEL, VariableCode::TEQUIP, VariableCode::EX] {
                fill_zero(&mut chara.data_integer_array[code.slot_index()]);
            }
            Self::set_default_stain_chara(chara, replace);
            for code in [VariableCode::PALAM, VariableCode::SOURCE, VariableCode::TCVAR] {
                fill_zero(&mut chara.data_integer_array[code.slot_index()]);
            }
        }
    }

    pub fn update_after_show_usercom(&mut self) {
        for code in [VariableCode::UP, VariableCode::DOWN, VariableCode::LOSEBASE] {
            fill_zero(&mut self.data_integer_array[code.slot_index()]);
        }
        for chara in &mut self.characters {
            for code in [VariableCode::DOWNBASE, VariableCode::CUP, VariableCode::CDOWN] {
                fill_zero(&mut chara.data_integer_array[code.slot_index()]);
            }
        }
    }

    pub fn update_after_input_com(&mut self) {
        for chara in &mut self.characters {
            fill_zero(&mut chara.data_integer_array[VariableCode::NOWEX.slot_index()]);
        }
    }

    pub fn update_after_source_check(&mut self) {
        for chara in &mut self.characters {
            fill_zero(&mut chara.data_integer_array[VariableCode::SOURCE.slot_index()]);
        }
    }

    pub fn item_sales(&self, item_no: i64, constant: &ConstantData) -> bool {
        let sales = self.int_1d(VariableCode::ITEMSALES);
        let names = constant.csv_name_list(CsvNameTable::Item);
        if item_no < 0 || (item_no as usize) >= sales.len() || (item_no as usize) >= names.len() {
            return false;
        }
        let i = item_no as usize;
        sales[i] != 0 && names[i].is_some()
    }

    pub fn buy_item(&mut self, item_no: i64, constant: &ConstantData) -> bool {
        if !self.item_sales(item_no, constant) {
            return false;
        }
        let i = item_no as usize;
        let Some(&price) = constant.item_price.get(i) else {
            return false;
        };
        let money = self.money();
        if money < price {
            return false;
        }
        self.set_money(money.wrapping_sub(price));
        if let Some(slot) = self.data_integer_array[VariableCode::ITEM.slot_index()].get_mut(i) {
            *slot = slot.wrapping_add(1);
        }
        self.set_bought(item_no);
        true
    }

    pub fn get_having_items_string(&self, constant: &ConstantData) -> String {
        let items = self.int_1d(VariableCode::ITEM);
        let names = constant.csv_name_list(CsvNameTable::Item);
        let mut out = String::from("所持アイテム：");
        let mut count = 0;
        for (i, &n) in items.iter().take(names.len()).enumerate() {
            if n == 0 {
                continue;
            }
            count += 1;
            if let Some(name) = &names[i] {
                out.push_str(name);
            }
            out.push_str(&format!("({n}) "));
        }
        if count == 0 {
            out.push_str("なし");
        }
        out
    }

    pub fn get_character_data_string(
        &self,
        target: i64,
        kind: CharacterPrintKind,
        constant: &ConstantData,
    ) -> Result<String, EmueraError> {
        let chara = &self.characters[chara_index(target, self.characters.len())?];
        let (code, table) = match kind {
            CharacterPrintKind::Abl => (VariableCode::ABL, CsvNameTable::Abl),
            CharacterPrintKind::Talent => (VariableCode::TALENT, CsvNameTable::Talent),
            CharacterPrintKind::Mark => (VariableCode::MARK, CsvNameTable::Mark),
            CharacterPrintKind::Exp => (VariableCode::EXP, CsvNameTable::Exp),
        };
        let array = &chara.data_integer_array[code.slot_index()];
        let names = constant.csv_name_list(table);
        let mut out = String::new();
        for (i, &v) in array.iter().enumerate() {
            if i >= names.len() {
                break;
            }
            if v == 0 {
                continue;
            }
            let Some(name) = names[i].as_deref().filter(|n| !n.is_empty()) else {
                continue;
            };
            match kind {
                CharacterPrintKind::Abl | CharacterPrintKind::Mark => {
                    out.push_str(&format!("{name}LV{v} "));
                }
                CharacterPrintKind::Talent => out.push_str(&format!("[{name}]")),
                CharacterPrintKind::Exp => out.push_str(&format!("{name}{v} ")),
            }
        }
        Ok(out)
    }

    /// `GetCharacterParamString`: `None` when the PALAM is zero and unnamed.
    pub fn get_character_param_string(
        &self,
        target: i64,
        param_code: usize,
        constant: &ConstantData,
    ) -> Result<Option<String>, EmueraError> {
        let chara = &self.characters[chara_index(target, self.characters.len())?];
        let palam = &chara.data_integer_array[VariableCode::PALAM.slot_index()];
        let param = *palam
            .get(param_code)
            .ok_or_else(|| EmueraError::code("存在しない名称を取得しようとしました"))?;
        let names = constant.csv_name_list(CsvNameTable::Palam);
        let name = names
            .get(param_code)
            .and_then(|n| n.as_deref())
            .unwrap_or("");
        if param == 0 && name.is_empty() {
            return Ok(None);
        }
        let lv = self.int_1d(VariableCode::PALAMLV);
        let lv_at = |i: usize| lv.get(i).copied().unwrap_or(0);
        let mut c = '-';
        let mut border = lv_at(1);
        for (idx, ch) in [(2usize, '='), (3, '>'), (4, '*')] {
            if param >= border {
                c = ch;
                border = lv_at(idx);
            }
        }
        let mut bar = String::from("[");
        if border <= 0 || border <= param {
            bar.extend(std::iter::repeat_n(c, 10));
        } else if param <= 0 {
            bar.extend(std::iter::repeat_n('.', 10));
        } else {
            let count = (((param as i128 * 10) / (border as i128)) as usize).min(10);
            bar.extend(std::iter::repeat_n(c, count));
            bar.extend(std::iter::repeat_n('.', 10 - count));
        }
        bar.push(']');
        Ok(Some(format!("{name}{bar}{param:>6}")))
    }
}

#[cfg(test)]
mod ops_tests {
    use super::*;

    fn make() -> (ConstantData, ReplaceConfig, VariableData) {
        let c = ConstantData::new();
        let r = ReplaceConfig::default();
        let v = VariableData::new(GameBase::default(), &c, &r);
        (c, r, v)
    }

    fn add_numbered(v: &mut VariableData, c: &ConstantData, r: &ReplaceConfig, n: usize) {
        for i in 0..n {
            let idx = v.add_pseudo_character(c, r);
            v.characters[idx].data_integer[VariableCode::NO.slot_index()] = 100 + i as i64;
        }
    }

    fn nos(v: &VariableData) -> Vec<i64> {
        v.characters.iter().map(|c| c.no()).collect()
    }

    #[test]
    fn scalar_accessors() {
        let (_, _, mut v) = make();
        v.set_result(5);
        v.set_result_x(&[1, 2, 3]);
        assert_eq!(v.result(), 1);
        v.set_results("hi");
        assert_eq!(v.results(), "hi");
        v.set_savedata_text("memo");
        assert_eq!(v.savedata_text(), "memo");
        assert_eq!(v.target(), 1);
        assert_eq!(v.assi(), -1);
    }

    #[test]
    fn delete_and_swap() {
        let (c, r, mut v) = make();
        add_numbered(&mut v, &c, &r, 4);
        assert!(v.del_characters(&[1, 1]).is_err());
        assert!(v.del_characters(&[9]).is_err());
        v.del_characters(&[0, 2]).unwrap();
        assert_eq!(nos(&v), vec![101, 103]);
        v.swap_chara(0, 1).unwrap();
        assert_eq!(nos(&v), vec![103, 101]);
        assert!(v.swap_chara(0, 5).is_err());
        v.add_copy_chara(0, &c, &r).unwrap();
        assert_eq!(nos(&v), vec![103, 101, 103]);
        v.del_all_characters();
        assert!(v.characters.is_empty());
    }

    #[test]
    fn pickup_preserves_target() {
        let (c, r, mut v) = make();
        add_numbered(&mut v, &c, &r, 4);
        v.set_target(2);
        v.set_master(0);
        v.pickup_chara(&[2, 0]).unwrap();
        assert_eq!(nos(&v), vec![102, 100]);
        assert_eq!(v.target(), 0);
        // Faithful to VariableEvaluator.PickUpChara: entries remapped by an earlier swap no longer
        // match the old MASTER number, so MASTER stays -1 here.
        assert_eq!(v.master(), -1);
        assert_eq!(v.assi(), -1);
    }

    #[test]
    fn begin_train_resets() {
        let (c, r, mut v) = make();
        add_numbered(&mut v, &c, &r, 1);
        v.characters[0].data_integer_array[VariableCode::PALAM.slot_index()][0] = 9;
        v.set_prevcom(4);
        v.update_in_begin_train(&r);
        assert_eq!(v.prevcom(), -1);
        assert_eq!(v.characters[0].data_integer_array[VariableCode::PALAM.slot_index()][0], 0);
        assert!(v.set_default_stain(3, &r).is_err());
        v.set_default_stain(0, &r).unwrap();
    }
}

#[cfg(test)]
mod lazy_array_tests {
    use super::*;

    #[test]
    fn lazy_array_2d_int_and_str() {
        let mut a = Array2D::new(4, 3, 0i64);
        assert!(!a.is_allocated());
        assert_eq!(a.get(2, 1), Some(&0));
        assert_eq!(a.get(4, 0), None);
        assert!(a.set(2, 1, 0));
        assert!(!a.is_allocated());
        assert!(!a.set(4, 0, 1));
        assert!(!a.is_allocated());

        assert!(a.set(2, 1, 42));
        assert!(a.is_allocated());
        assert_eq!(a.get(2, 1), Some(&42));
        assert_eq!(a.get(0, 0), Some(&0));

        let mut b = Array2D::new(4, 3, 0i64);
        assert_ne!(a, b);
        b.set(2, 1, 42);
        assert_eq!(a, b);

        a.fill(0);
        assert!(!a.is_allocated());
        let mut zero_alloc = Array2D::new(4, 3, 5i64);
        assert!(zero_alloc.is_allocated());
        zero_alloc.set(0, 0, 0);
        for x in 0..4 {
            for y in 0..3 {
                zero_alloc.set(x, y, 0);
            }
        }
        assert!(zero_alloc.is_allocated());
        assert_eq!(a, zero_alloc);
        assert_eq!(zero_alloc, a);
        assert_ne!(a, Array2D::new(3, 4, 0i64));

        // Permute unallocated stays unallocated.
        a.permute_first_dim(&[3, 2, 1, 0]);
        assert!(!a.is_allocated());
        // Permute allocated reverses rows.
        a.set(0, 2, 7);
        a.set(3, 1, 9);
        a.permute_first_dim(&[3, 2, 1, 0]);
        assert_eq!(a.get(0, 1), Some(&9));
        assert_eq!(a.get(3, 2), Some(&7));
        assert_eq!(a.get(0, 2), Some(&0));

        // String Array2D
        let mut s = Array2D::<Option<String>>::new(2, 2, None);
        assert!(!s.is_allocated());
        assert_eq!(s.get(1, 1), Some(&None));
        assert!(s.set(1, 1, None));
        assert!(!s.is_allocated());
        assert!(s.set(0, 1, Some("hi".to_owned())));
        assert!(s.is_allocated());
        assert_eq!(s.get(0, 1).and_then(|v| v.as_deref()), Some("hi"));
        s.fill(None);
        assert!(!s.is_allocated());
    }

    #[test]
    fn lazy_array_3d_int_and_str() {
        let mut a = Array3D::new(3, 2, 2, 0i64);
        assert!(!a.is_allocated());
        assert_eq!(a.get(2, 1, 1), Some(&0));
        assert_eq!(a.get(3, 0, 0), None);
        assert!(a.set(1, 0, 1, 0));
        assert!(!a.is_allocated());
        assert!(!a.set(3, 0, 0, 5));

        assert!(a.set(0, 1, 1, 11));
        assert!(a.set(2, 0, 1, 22));
        assert!(a.is_allocated());

        let unalloc = Array3D::new(3, 2, 2, 0i64);
        assert_ne!(a, unalloc);
        let mut alloc_zero = Array3D::new(3, 2, 2, 1i64);
        for x in 0..3 {
            for y in 0..2 {
                for z in 0..2 {
                    alloc_zero.set(x, y, z, 0);
                }
            }
        }
        assert_eq!(unalloc, alloc_zero);
        assert_eq!(alloc_zero, unalloc);

        a.permute_first_dim(&[2, 1, 0]);
        assert_eq!(a.get(0, 0, 1), Some(&22));
        assert_eq!(a.get(2, 1, 1), Some(&11));

        a.fill(0);
        assert!(!a.is_allocated());
        assert_eq!(a, unalloc);

        let mut s = Array3D::<Option<String>>::new(2, 2, 2, None);
        assert!(!s.is_allocated());
        assert_eq!(s.get(1, 1, 1), Some(&None));
        assert!(s.set(1, 0, 1, Some("abc".to_owned())));
        assert!(s.is_allocated());
        s.fill(None);
        assert!(!s.is_allocated());
    }
}

#[cfg(test)]
mod user_storage_tests {
    use super::*;

    #[test]
    fn local_writes_check_the_name_before_reusing_a_slot() {
        let mut store = LocalStore::default();
        let code = VariableCode::LOCAL;
        store.insert_linked(code, "FIRST", 0, vec![1]);
        store.insert_linked(code, "SECOND", 1, vec![2, 3]);
        assert!(store.existing_row_mut(code, "MISSING", 0).is_none());
        assert!(store.row(code, "MISSING", 0).is_none());
        store.existing_row_mut(code, "SECOND", 0).unwrap()[1] = 4;
        assert_eq!(store.row(code, "FIRST", 0).unwrap(), &[1]);
        assert_eq!(store.row(code, "SECOND", 1).unwrap(), &[2, 4]);
    }

    #[test]
    fn linked_rows_keep_initializer_until_first_access() {
        let mut store = UserVarStore::default();
        let mut def = UserDefinedVarDef {
            name: "EMPTY".into(), is_str: false, is_savedata: true, is_global: true,
            is_const: false, is_ref: false, chara_data: false, scope: UserDefScope::Global,
            lengths: vec![8], default_int: vec![], default_str: vec![],
        };
        store.insert_definition(&def);
        assert_eq!(store.untouched_default_len(0, "EMPTY", false), Some(8));
        def.name = "INITIAL".into();
        def.default_int = vec![7, 13];
        store.insert_definition(&def);
        assert!(store.slots[1].1.value.get().is_none());
        assert_eq!(store.get_slot(1, "INITIAL"), Some(&UserDefinedVarStorage::Int1D(vec![7,13,0,0,0,0,0,0])));
        assert!(store.slots[1].1.value.get().is_some());
        assert!(store.slots[0].1.value.get().is_none());
        let mut decoded: UserVarStore = serde_json::from_value(serde_json::to_value(&store).unwrap()).unwrap();
        // A stale link must still select the saved variable by name.
        assert_eq!(decoded.get_slot_mut(0, "INITIAL").as_deref(), store.get("INITIAL"));
    }
}
