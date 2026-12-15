use crate::constant::{CharacterTemplate, CompactIndexMap, ConstantData};
use crate::var_code::{
    COUNT_CHARACTER_INTEGER, COUNT_CHARACTER_INTEGER_ARRAY_2D,
    COUNT_CHARACTER_STRING, COUNT_CHARACTER_STRING_ARRAY_2D,
    VariableCode,
};
use crate::variable::{Array2D, UserDefinedVarDef};
use emuera_core::ReplaceConfig;
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::{Index, IndexMut};
use std::sync::{Arc, OnceLock};

/// User-defined character variable storage (`#DIM CHARADATA`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserDefCharaArray {
    Int1D(Vec<i64>),
    Int2D(Array2D<i64>),
    Str1D(Vec<Option<String>>),
    Str2D(Array2D<Option<String>>),
}

impl UserDefCharaArray {
    pub fn from_def(def: &UserDefinedVarDef) -> Self {
        ArrayShape::from(def).allocate_user()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrayShape {
    Int1D(usize),
    Int2D(usize, usize),
    Str1D(usize),
    Str2D(usize, usize),
}

impl From<&UserDefinedVarDef> for ArrayShape {
    fn from(def: &UserDefinedVarDef) -> Self {
        match (def.is_str, def.lengths.as_slice()) {
            (false, [n]) => Self::Int1D(*n),
            (false, [rows, cols]) => Self::Int2D(*rows, *cols),
            (true, [n]) => Self::Str1D(*n),
            (true, [rows, cols]) => Self::Str2D(*rows, *cols),
            (false, _) => Self::Int1D(0),
            (true, _) => Self::Str1D(0),
        }
    }
}

impl ArrayShape {
    fn allocate_user(self) -> UserDefCharaArray {
        match self {
            Self::Int1D(n) => UserDefCharaArray::Int1D(vec![0; n]),
            Self::Int2D(rows, cols) => UserDefCharaArray::Int2D(Array2D::new(rows, cols, 0)),
            Self::Str1D(n) => UserDefCharaArray::Str1D(vec![None; n]),
            Self::Str2D(rows, cols) => UserDefCharaArray::Str2D(Array2D::new(rows, cols, None)),
        }
    }
}

#[derive(Debug, Clone)]
struct ArraySlot<T> {
    value: OnceLock<T>,
    // Only used for loaded rows with a long tail of defaults. Once materialized,
    // value takes precedence, and the first mutable borrow discards the prefix.
    prefix: Option<Box<T>>,
}

impl<T> ArraySlot<T> {
    fn materialize_mut(&mut self, shape: ArrayShape, allocate: fn(ArrayShape, Option<&T>) -> T) -> &mut T {
        if self.value.get().is_none() {
            self.value = OnceLock::from(allocate(shape, self.prefix.as_deref()));
        }
        self.prefix = None;
        self.value.get_mut().unwrap()
    }
}

/// Per-character array slots. Borrowing a slot as an array materializes only that slot.
/// The serialized representation is the same sequence of arrays as before.
#[derive(Debug, Clone)]
pub struct CharacterArrays<T> {
    shapes: Arc<[ArrayShape]>,
    slots: Vec<ArraySlot<T>>,
    allocate: fn(ArrayShape, Option<&T>) -> T,
}

impl<T> CharacterArrays<T> {
    fn new(shapes: impl IntoIterator<Item = ArrayShape>, allocate: fn(ArrayShape, Option<&T>) -> T) -> Self {
        Self::with_shapes(shapes.into_iter().collect(), allocate)
    }

    fn with_shapes(shapes: Arc<[ArrayShape]>, allocate: fn(ArrayShape, Option<&T>) -> T) -> Self {
        Self {
            slots: (0..shapes.len()).map(|_| ArraySlot { value: OnceLock::new(), prefix: None }).collect(),
            shapes,
            allocate,
        }
    }

    // Pushed and deserialized slots always carry a value and have no template entry.
    fn shape(&self, index: usize) -> ArrayShape {
        self.shapes.get(index).copied().unwrap_or(ArrayShape::Int1D(0))
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn expand(&self, index: usize) -> T {
        (self.allocate)(self.shape(index), self.slots[index].prefix.as_deref())
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        let slot = self.slots.get(index)?;
        Some(slot.value.get_or_init(|| self.expand(index)))
    }

    /// Returns a stored slot only if already materialized, without expanding defaults.
    pub fn get_loaded(&self, index: usize) -> Option<&T> {
        self.slots.get(index)?.value.get()
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let shape = self.shape(index);
        let slot = self.slots.get_mut(index)?;
        Some(slot.materialize_mut(shape, self.allocate))
    }

    pub fn push(&mut self, value: T) {
        self.slots.push(ArraySlot { value: OnceLock::from(value), prefix: None });
    }

    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &T> + DoubleEndedIterator {
        self.into_iter()
    }

    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = &mut T> + DoubleEndedIterator {
        let allocate = self.allocate;
        let shapes = &self.shapes;
        self.slots.iter_mut().enumerate().map(move |(index, slot)| {
            let shape = shapes.get(index).copied().unwrap_or(ArrayShape::Int1D(0));
            slot.materialize_mut(shape, allocate)
        })
    }
}

fn expand_1d<T: Default + Clone>(shape: ArrayShape, prefix: Option<&Vec<T>>) -> Vec<T> {
    let ArrayShape::Int1D(len) = shape else { unreachable!() };
    let mut data = vec![T::default(); len];
    if let Some(values) = prefix {
        data[..values.len()].clone_from_slice(values);
    }
    data
}

impl<T: Default + Clone> CharacterArrays<Vec<T>> {
    pub(crate) fn default_1d(lengths: &[usize]) -> Self {
        Self::new(lengths.iter().copied().map(ArrayShape::Int1D), expand_1d)
    }

    pub(crate) fn reset_default(&mut self, index: usize) {
        self.slots[index].prefix = None;
        if matches!(
            self.shape(index),
            ArrayShape::Int1D(len) | ArrayShape::Str1D(len)
                if self.slots[index].value.get().is_some_and(|v| v.len() == len)
        ) {
            self.slots[index].value.take();
        } else if let Some(values) = self.slots[index].value.get_mut() {
            values.fill(T::default());
        }
    }
}

/// Rows at least this long keep only their stored values while those end in the first half.
const COMPACT_ROW_LEN: usize = 512;

impl CharacterArrays<Vec<i64>> {
    /// Keep at most half a large row after loading. The shape still defines the
    /// length visible to ERB, and full-slice operations restore all trailing zeros.
    pub fn compact_zero_tails(&mut self) {
        for (slot, shape) in self.slots.iter_mut().zip(self.shapes.iter()) {
            let ArrayShape::Int1D(len) = *shape else { continue };
            let Some(row) = slot.value.get() else { continue };
            if len < COMPACT_ROW_LEN || row.len() != len {
                continue;
            }
            let used = row.iter().rposition(|&x| x != 0).map_or(0, |i| i + 1);
            if used <= len / 2 {
                slot.prefix = (used > 0).then(|| Box::new(row[..used].to_vec()));
                slot.value.take();
            }
        }
    }

    /// Stores one element of a one-dimensional row (`index` within its length). A long row
    /// that is not allocated grows only its stored prefix while the element is in its first
    /// half, like a row compacted by [`Self::compact_zero_tails`]: games such as eraOCG set a
    /// few `CFLAG`s of 10000 on each of 1600 characters. Writing zero beyond the stored prefix
    /// keeps the row unallocated even when `index` is in the upper half.
    pub fn set_element_1d(&mut self, slot: usize, index: usize, value: i64) {
        let shape = self.shape(slot);
        let row = &mut self.slots[slot];
        if row.value.get().is_none()
            && let ArrayShape::Int1D(len) = shape
            && index < len
        {
            if value == 0 && row.prefix.as_deref().is_none_or(|prefix| index >= prefix.len()) {
                return;
            }
            if len >= COMPACT_ROW_LEN && index < len / 2 {
                match &mut row.prefix {
                    Some(prefix) if index < prefix.len() => prefix[index] = value,
                    _ if value == 0 => {}
                    Some(prefix) => {
                        prefix.resize(index + 1, 0);
                        prefix[index] = value;
                    }
                    None => {
                        let mut prefix = vec![0; index + 1];
                        prefix[index] = value;
                        row.prefix = Some(Box::new(prefix));
                    }
                }
                return;
            }
        }
        row.materialize_mut(shape, self.allocate)[index] = value;
    }

    /// The initialized part and logical length for binary encoding.
    pub fn compact_prefix(&self, index: usize) -> Option<(&[i64], usize)> {
        let slot = self.slots.get(index)?;
        if slot.value.get().is_some() {
            return None;
        }
        let ArrayShape::Int1D(len) = self.shape(index) else { return None };
        Some((slot.prefix.as_deref()?.as_slice(), len))
    }
}

impl<T> CharacterArrays<T> {
    /// Logical length only when this slot still consists entirely of implicit defaults.
    pub fn unallocated_len_1d(&self, slot: usize) -> Option<usize> {
        let row = self.slots.get(slot)?;
        if row.value.get().is_some() || row.prefix.is_some() {
            return None;
        }
        match self.shape(slot) {
            ArrayShape::Int1D(len) | ArrayShape::Str1D(len) => Some(len),
            _ => None,
        }
    }
}

impl<T> CharacterArrays<Vec<T>> {
    /// Returns the logical length and a stored element without allocating a default array.
    /// A missing element inside the logical length has the variable's default value.
    pub fn element_1d(&self, slot: usize, index: usize) -> (usize, Option<&T>) {
        let shape = self.shape(slot);
        let slot = &self.slots[slot];
        if let Some(value) = slot.value.get() {
            return (value.len(), value.get(index));
        }
        match shape {
            ArrayShape::Int1D(len) | ArrayShape::Str1D(len) => (len, slot.prefix.as_ref().and_then(|p| p.get(index))),
            _ => unreachable!("a one-dimensional slot must have a length"),
        }
    }
}

impl<T> Index<usize> for CharacterArrays<T> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        self.get(index).expect("character array index out of bounds")
    }
}

impl<T> IndexMut<usize> for CharacterArrays<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        self.get_mut(index).expect("character array index out of bounds")
    }
}

pub struct CharacterArrayIter<'a, T> {
    arrays: &'a CharacterArrays<T>,
    range: std::ops::Range<usize>,
}

impl<'a, T> Iterator for CharacterArrayIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().map(|index| &self.arrays[index])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.range.size_hint()
    }
}

impl<T> DoubleEndedIterator for CharacterArrayIter<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|index| &self.arrays[index])
    }
}

impl<T> ExactSizeIterator for CharacterArrayIter<'_, T> {}

impl<'a, T> IntoIterator for &'a CharacterArrays<T> {
    type Item = &'a T;
    type IntoIter = CharacterArrayIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        CharacterArrayIter { arrays: self, range: 0..self.len() }
    }
}

impl<T: PartialEq> PartialEq for CharacterArrays<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.slots.iter().zip(&other.slots).enumerate().all(|(index, (a, b))| {
            match (a.value.get(), b.value.get()) {
                (Some(a), Some(b)) => a == b,
                (Some(a), None) => *a == other.expand(index),
                (None, Some(b)) => self.expand(index) == *b,
                // Written prefixes may end in different runs of zeros.
                (None, None) => self.shape(index) == other.shape(index)
                    && (a.prefix == b.prefix || self.expand(index) == other.expand(index)),
            }
        })
    }
}

impl<T: Eq> Eq for CharacterArrays<T> {}

impl<T: Serialize> Serialize for CharacterArrays<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.len()))?;
        for (index, slot) in self.slots.iter().enumerate() {
            if let Some(value) = slot.value.get() {
                seq.serialize_element(value)?;
            } else {
                seq.serialize_element(&self.expand(index))?;
            }
        }
        seq.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for CharacterArrays<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A deserialized slot already has its complete array, including its length.
        let slots = Vec::<T>::deserialize(deserializer)?.into_iter().map(|value| ArraySlot {
            value: OnceLock::from(value), prefix: None,
        }).collect();
        Ok(Self { shapes: Arc::default(), slots, allocate: |_, _| unreachable!("deserialized slots are initialized") })
    }
}

/// Owns the roster and shares shape tables when a save reader supplies a fresh character.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CharacterList(Vec<CharacterData>);

impl CharacterList {
    pub fn push(&mut self, mut character: CharacterData) {
        fn share<T>(current: &mut CharacterArrays<T>, previous: &CharacterArrays<T>) {
            if !Arc::ptr_eq(&current.shapes, &previous.shapes) && current.shapes == previous.shapes {
                current.shapes = previous.shapes.clone();
            }
        }
        if let Some(template) = self.0.last() {
            share(&mut character.data_integer_array, &template.data_integer_array);
            share(&mut character.data_string_array, &template.data_string_array);
            share(&mut character.user_def_vars, &template.user_def_vars);
        }
        self.0.push(character);
    }
}

impl Extend<CharacterData> for CharacterList {
    fn extend<I: IntoIterator<Item = CharacterData>>(&mut self, characters: I) {
        for character in characters {
            self.push(character);
        }
    }
}

impl std::ops::Deref for CharacterList {
    type Target = Vec<CharacterData>;

    fn deref(&self) -> &Self::Target { &self.0 }
}

impl std::ops::DerefMut for CharacterList {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}

impl<'a> IntoIterator for &'a CharacterList {
    type Item = &'a CharacterData;
    type IntoIter = std::slice::Iter<'a, CharacterData>;

    fn into_iter(self) -> Self::IntoIter { self.0.iter() }
}

impl<'a> IntoIterator for &'a mut CharacterList {
    type Item = &'a mut CharacterData;
    type IntoIter = std::slice::IterMut<'a, CharacterData>;

    fn into_iter(self) -> Self::IntoIter { self.0.iter_mut() }
}

/// Runtime character instance (`CharacterData.cs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterData {
    pub data_integer: [i64; COUNT_CHARACTER_INTEGER],
    pub data_string: [Option<String>; COUNT_CHARACTER_STRING],
    pub data_integer_array: CharacterArrays<Vec<i64>>,
    pub data_string_array: CharacterArrays<Vec<Option<String>>>,
    pub data_integer_array_2d: Vec<Array2D<i64>>,
    pub data_string_array_2d: Vec<Array2D<Option<String>>>,
    pub user_def_vars: CharacterArrays<UserDefCharaArray>,
}

impl CharacterData {
    pub fn empty(constant: &ConstantData, user_def_chara_defs: &[UserDefinedVarDef]) -> Self {
        Self::empty_with_template(constant, user_def_chara_defs, None)
    }

    fn empty_with_template(
        constant: &ConstantData,
        defs: &[UserDefinedVarDef],
        previous: Option<&Self>,
    ) -> Self {
        fn shapes<T>(
            previous: Option<&CharacterArrays<T>>,
            requested: impl Iterator<Item = ArrayShape> + Clone,
        ) -> Arc<[ArrayShape]> {
            if let Some(template) = previous
                && requested.clone().eq(template.shapes.iter().copied())
            {
                Arc::clone(&template.shapes)
            } else {
                requested.collect()
            }
        }

        let data_integer_array = CharacterArrays::with_shapes(
            shapes(previous.map(|ch| &ch.data_integer_array),
                constant.character_int_array_length.iter().copied().map(ArrayShape::Int1D)),
            expand_1d,
        );
        let data_string_array = CharacterArrays::with_shapes(
            shapes(previous.map(|ch| &ch.data_string_array),
                constant.character_str_array_length.iter().copied().map(ArrayShape::Str1D)),
            |shape, _| match shape {
                ArrayShape::Str1D(len) => vec![None; len],
                _ => unreachable!(),
            },
        );
        let mut data_integer_array_2d = Vec::with_capacity(COUNT_CHARACTER_INTEGER_ARRAY_2D);
        for &(d0, d1) in &constant.character_int_array_2d_length {
            data_integer_array_2d.push(Array2D::new(d0, d1, 0));
        }
        let mut data_string_array_2d = Vec::with_capacity(COUNT_CHARACTER_STRING_ARRAY_2D);
        for &(d0, d1) in &constant.character_str_array_2d_length {
            data_string_array_2d.push(Array2D::new(d0, d1, None));
        }
        let user_def_vars = CharacterArrays::with_shapes(
            shapes(previous.map(|ch| &ch.user_def_vars),
                defs.iter().filter(|d| d.chara_data).map(ArrayShape::from)),
            |shape, _| shape.allocate_user(),
        );

        Self {
            data_integer: [0; COUNT_CHARACTER_INTEGER],
            data_string: Default::default(),
            data_integer_array,
            data_string_array,
            data_integer_array_2d,
            data_string_array_2d,
            user_def_vars,
        }
    }

    pub fn from_template(
        tmpl: &CharacterTemplate,
        constant: &ConstantData,
        replace: &ReplaceConfig,
        user_def_chara_defs: &[UserDefinedVarDef],
    ) -> Self {
        Self::from_shared_template(tmpl, constant, replace, user_def_chara_defs, None)
    }

    pub(crate) fn from_shared_template(
        tmpl: &CharacterTemplate,
        constant: &ConstantData,
        replace: &ReplaceConfig,
        user_def_chara_defs: &[UserDefinedVarDef],
        previous: Option<&Self>,
    ) -> Self {
        let mut ch = Self::empty_with_template(constant, user_def_chara_defs, previous);
        ch.data_integer[VariableCode::NO.slot_index()] = tmpl.no;
        ch.data_string[VariableCode::NAME.slot_index()] = tmpl.name.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::CALLNAME.slot_index()] = tmpl.callname.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::NICKNAME.slot_index()] = tmpl.nickname.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::MASTERNAME.slot_index()] = tmpl.mastername.as_deref().map(str::to_owned);

        // Element writes leave long rows (CFLAG) unallocated past their last CSV value.
        fn set(ints: &mut CharacterArrays<Vec<i64>>, code: VariableCode, values: &CompactIndexMap<i64>) {
            let slot = code.slot_index();
            let len = ints.element_1d(slot, 0).0;
            for (k, &v) in values.iter().filter(|(k, _)| *k < len) {
                ints.set_element_1d(slot, k, v);
            }
        }
        let ints = &mut ch.data_integer_array;
        set(ints, VariableCode::MAXBASE, &tmpl.maxbase);
        set(ints, VariableCode::BASE, &tmpl.maxbase);
        set(ints, VariableCode::MARK, &tmpl.mark);
        set(ints, VariableCode::EXP, &tmpl.exp);
        set(ints, VariableCode::ABL, &tmpl.abl);
        set(ints, VariableCode::TALENT, &tmpl.talent);
        if replace.relation_def != 0 {
            let rel_arr = &mut ints[VariableCode::RELATION.slot_index()];
            rel_arr.fill(replace.relation_def);
            for (k, &v) in tmpl.relation.iter() {
                if let Some(slot) = rel_arr.get_mut(k) {
                    *slot = v;
                }
            }
        } else {
            set(ints, VariableCode::RELATION, &tmpl.relation);
        }
        set(ints, VariableCode::CFLAG, &tmpl.cflag);
        set(ints, VariableCode::EQUIP, &tmpl.equip);
        set(ints, VariableCode::JUEL, &tmpl.juel);
        for (k, v) in tmpl.cstr.iter() {
            if let Some(slot) = ch.data_string_array[VariableCode::CSTR.slot_index()].get_mut(k) {
                *slot = Some(v.as_ref().to_owned());
            }
        }
        ch
    }

    /// Deep copy including user-defined character variables (`private mod v8` fix).
    pub fn deep_clone(&self) -> Self {
        self.clone()
    }

    pub fn no(&self) -> i64 {
        self.data_integer[VariableCode::NO.slot_index()]
    }

    pub fn name(&self) -> &str {
        self.data_string[VariableCode::NAME.slot_index()]
            .as_deref()
            .unwrap_or("")
    }

    pub fn callname(&self) -> &str {
        self.data_string[VariableCode::CALLNAME.slot_index()]
            .as_deref()
            .unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::variable::UserDefScope;

    #[test]
    fn character_arrays_json_round_trip_preserves_user_array_shapes_and_values() {
        let mut arrays = CharacterArrays::new(
            [
                ArrayShape::Int1D(3),
                ArrayShape::Int2D(2, 4),
                ArrayShape::Str1D(2),
                ArrayShape::Str2D(3, 2),
            ],
            |shape, _| shape.allocate_user(),
        );
        let UserDefCharaArray::Int2D(integers) = &mut arrays[1] else {
            panic!("expected a 2D integer array");
        };
        assert!(integers.set(1, 3, -7));
        let UserDefCharaArray::Str1D(strings) = &mut arrays[2] else {
            panic!("expected a 1D string array");
        };
        strings[1] = Some("character text".into());

        let json = serde_json::to_vec(&arrays).expect("serialize user arrays");
        assert!(arrays.slots[0].value.get().is_none());
        assert!(arrays.slots[3].value.get().is_none());
        let decoded: CharacterArrays<UserDefCharaArray> =
            serde_json::from_slice(&json).expect("deserialize user arrays");

        let mut integers = Array2D::new(2, 4, 0);
        assert!(integers.set(1, 3, -7));
        let expected = [
            UserDefCharaArray::Int1D(vec![0, 0, 0]),
            UserDefCharaArray::Int2D(integers),
            UserDefCharaArray::Str1D(vec![None, Some("character text".into())]),
            UserDefCharaArray::Str2D(Array2D::new(3, 2, None)),
        ];
        assert!(decoded.iter().eq(&expected));
        assert_eq!(json, serde_json::to_vec(&expected).unwrap());
    }

    #[test]
    fn compact_rows_preserve_length_values_and_clone_independence() {
        let mut rows = CharacterArrays::<Vec<i64>>::default_1d(&[10000, 512, 512]);
        rows[0][800] = -9;
        rows[1][510] = 4;
        rows[2][0] = 0;
        let dense = rows.clone();
        rows.compact_zero_tails();
        assert_eq!(rows.element_1d(0, 800), (10000, Some(&-9)));
        assert_eq!(rows.element_1d(0, 9999), (10000, None));
        assert!(rows.compact_prefix(1).is_none());
        assert_eq!(rows.unallocated_len_1d(2), Some(512));
        assert_eq!(rows, dense);
        assert_eq!(serde_json::to_vec(&rows).unwrap(), serde_json::to_vec(&dense).unwrap());
        assert_eq!(rows.compact_prefix(0).unwrap().0.len(), 801);
        let mut changed = rows.clone();
        changed[0][9999] = 1;
        assert_eq!(changed[0][800], -9);
        assert_eq!(rows[0][9999], 0);
        rows[0][800] = 0;
        assert_eq!(rows.element_1d(0, 800).1, Some(&0));
        assert_ne!(rows, changed);
    }

    #[test]
    fn element_writes_keep_long_rows_as_prefixes() {
        let mut rows = CharacterArrays::<Vec<i64>>::default_1d(&[10000, 100, 10000]);
        rows.set_element_1d(0, 0, 0);
        assert_eq!(rows.unallocated_len_1d(0), Some(10000), "storing a default allocates nothing");
        rows.set_element_1d(0, 300, 7);
        rows.set_element_1d(0, 12, -1);
        rows.set_element_1d(0, 4000, 0);
        assert_eq!(rows.compact_prefix(0).map(|(prefix, len)| (prefix.len(), len)), Some((301, 10000)));
        assert_eq!(rows.element_1d(0, 300), (10000, Some(&7)));
        assert_eq!(rows.element_1d(0, 12), (10000, Some(&-1)));
        assert_eq!(rows.element_1d(0, 9999), (10000, None));
        // Short rows and the second half of long rows are allocated as before.
        rows.set_element_1d(1, 3, 5);
        assert!(rows.compact_prefix(1).is_none() && rows.unallocated_len_1d(1).is_none());
        rows.set_element_1d(0, 5000, 2);
        assert!(rows.compact_prefix(0).is_none());
        assert_eq!((rows[0][300], rows[0][12], rows[0][5000], rows[0].len()), (7, -1, 2, 10000));
        // Prefixes that differ only in trailing zeros hold the same row.
        let mut a = CharacterArrays::<Vec<i64>>::default_1d(&[10000, 100, 10000]);
        let mut b = a.clone();
        a.set_element_1d(2, 40, 1);
        a.set_element_1d(2, 40, 0);
        b.set_element_1d(2, 3, 0);
        assert_eq!(a, b);
        b.set_element_1d(2, 40, 1);
        assert_ne!(a, b);
    }

    #[test]
    fn upper_half_zero_writes_keep_rows_unallocated_and_reset_default_frees_rows() {
        let mut rows = CharacterArrays::<Vec<i64>>::default_1d(&[10000, 100, 10000]);
        rows.set_element_1d(0, 9999, 0);
        rows.set_element_1d(0, 5000, 0);
        assert_eq!(rows.unallocated_len_1d(0), Some(10000));
        rows.set_element_1d(0, 100, 42);
        rows.set_element_1d(0, 8000, 0);
        assert_eq!(rows.compact_prefix(0).map(|(p, l)| (p.len(), l)), Some((101, 10000)));
        assert!(rows.get_loaded(0).is_none());

        rows.set_element_1d(0, 8000, 99);
        assert_eq!(rows.get_loaded(0).map(Vec::len), Some(10000));
        assert_eq!(rows[0][8000], 99);
        rows.set_element_1d(0, 8000, 0);
        rows.compact_zero_tails();
        assert_eq!(rows.compact_prefix(0).map(|(p, l)| (p.len(), l)), Some((101, 10000)));

        rows.set_element_1d(1, 50, 7);
        assert!(rows.get_loaded(1).is_some());
        rows.reset_default(1);
        assert!(rows.get_loaded(1).is_none());
        assert_eq!(rows[1][50], 0);
    }

    #[test]
    fn character_arrays_match_legacy_dense_builtin_json() {
        let mut integers = CharacterArrays::new(
            [ArrayShape::Int1D(3), ArrayShape::Int1D(2), ArrayShape::Int1D(0)],
            expand_1d::<i64>,
        );
        integers[1][1] = -7;
        let legacy_integers = vec![vec![0_i64, 0, 0], vec![0, -7], vec![]];
        let legacy_json = serde_json::to_vec(&legacy_integers).unwrap();
        assert_eq!(serde_json::to_vec(&integers).unwrap(), legacy_json);
        assert!(integers.slots[0].value.get().is_none());
        assert!(integers.slots[2].value.get().is_none());
        let decoded: CharacterArrays<Vec<i64>> = serde_json::from_slice(&legacy_json).unwrap();
        assert!(decoded.iter().eq(&legacy_integers));

        let mut strings = CharacterArrays::new(
            [ArrayShape::Str1D(2), ArrayShape::Str1D(3)],
            |shape, _| match shape {
                ArrayShape::Str1D(len) => vec![None::<String>; len],
                _ => unreachable!(),
            },
        );
        strings[1][0] = Some("".into());
        strings[1][2] = Some("ひだまり".into());
        let legacy_strings = vec![
            vec![None, None],
            vec![Some(String::new()), None, Some(String::from("ひだまり"))],
        ];
        let legacy_json = serde_json::to_vec(&legacy_strings).unwrap();
        assert_eq!(serde_json::to_vec(&strings).unwrap(), legacy_json);
        assert!(strings.slots[0].value.get().is_none());
        let decoded: CharacterArrays<Vec<Option<String>>> =
            serde_json::from_slice(&legacy_json).unwrap();
        assert!(decoded.iter().eq(&legacy_strings));
    }

    #[test]
    fn unused_character_arrays_stay_unallocated_and_clones_are_independent() {
        let mut constant = ConstantData::default();
        let int_slot = VariableCode::CFLAG.slot_index();
        let str_slot = VariableCode::CSTR.slot_index();
        constant.character_int_array_length[int_slot] = 4096;
        constant.character_str_array_length[str_slot] = 4096;
        let def = UserDefinedVarDef {
            name: "USER".into(),
            is_str: true,
            is_savedata: true,
            is_global: false,
            is_const: false,
            is_ref: false,
            chara_data: true,
            scope: UserDefScope::Global,
            lengths: vec![4096],
            default_int: vec![],
            default_str: vec![],
        };

        let original = CharacterData::empty(&constant, &[def]);
        assert_eq!(original.data_integer_array.element_1d(int_slot, 4095), (4096, None));
        assert_eq!(original.data_string_array.element_1d(str_slot, 0), (4096, None));
        assert!(original.data_integer_array.slots.iter().all(|slot| slot.value.get().is_none()));
        assert!(original.data_string_array.slots.iter().all(|slot| slot.value.get().is_none()));
        assert!(original.user_def_vars.slots[0].value.get().is_none());

        let mut cloned = original.deep_clone();
        cloned.data_integer_array[int_slot][4095] = -7;
        cloned.data_string_array[str_slot][12] = Some("character text".into());
        let UserDefCharaArray::Str1D(values) = &mut cloned.user_def_vars[0] else {
            panic!("expected string array");
        };
        assert_eq!(values.len(), 4096);
        assert_eq!(values[4095], None);
        values[4095] = Some("user".into());
        assert_eq!(cloned.data_integer_array[int_slot][4095], -7);
        assert_eq!(cloned.data_integer_array[int_slot][0], 0);
        assert_eq!(cloned.data_string_array[str_slot][12].as_deref(), Some("character text"));
        assert_eq!(cloned.deep_clone(), cloned);
        assert_eq!(original.data_integer_array.element_1d(int_slot, 4095), (4096, None));
        assert!(original.user_def_vars.slots[0].value.get().is_none());
    }
}

#[cfg(test)]
mod shared_shape_tests {
    use super::*;

    #[test]
    fn new_characters_share_shapes_but_own_values_and_push_overrides() {
        let c = ConstantData::new();
        let a = CharacterData::empty(&c, &[]);
        let mut b = CharacterData::empty_with_template(&c, &[], Some(&a));
        assert!(Arc::ptr_eq(&a.data_integer_array.shapes, &b.data_integer_array.shapes));
        assert!(Arc::ptr_eq(&a.data_string_array.shapes, &b.data_string_array.shapes));
        let n = b.data_integer_array.len();
        b.data_integer_array.push(vec![42, 73]);
        assert_eq!(b.data_integer_array.element_1d(n, 1), (2, Some(&73)));
        assert_eq!(a.data_integer_array.len(), n);
    }
}
