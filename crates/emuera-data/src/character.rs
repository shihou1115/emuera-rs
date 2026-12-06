use crate::constant::{CharacterTemplate, ConstantData};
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
use std::sync::OnceLock;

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
            _ => Self::Int1D(0),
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
    shape: ArrayShape,
    value: OnceLock<T>,
}

impl<T> ArraySlot<T> {
    fn materialize_mut(&mut self, allocate: fn(ArrayShape) -> T) -> &mut T {
        if self.value.get().is_none() {
            self.value = OnceLock::from(allocate(self.shape));
        }
        self.value.get_mut().unwrap()
    }
}

/// Per-character array slots. Borrowing a slot as an array materializes only that slot.
/// The serialized representation is the same sequence of arrays as before.
#[derive(Debug, Clone)]
pub struct CharacterArrays<T> {
    slots: Vec<ArraySlot<T>>,
    allocate: fn(ArrayShape) -> T,
}

impl<T> CharacterArrays<T> {
    fn new(shapes: impl IntoIterator<Item = ArrayShape>, allocate: fn(ArrayShape) -> T) -> Self {
        Self {
            slots: shapes.into_iter().map(|shape| ArraySlot { shape, value: OnceLock::new() }).collect(),
            allocate,
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        let slot = self.slots.get(index)?;
        Some(slot.value.get_or_init(|| (self.allocate)(slot.shape)))
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        let slot = self.slots.get_mut(index)?;
        Some(slot.materialize_mut(self.allocate))
    }

    pub fn push(&mut self, value: T) {
        self.slots.push(ArraySlot { shape: ArrayShape::Int1D(0), value: OnceLock::from(value) });
    }

    pub fn first_mut(&mut self) -> Option<&mut T> {
        self.get_mut(0)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &T> + DoubleEndedIterator {
        self.into_iter()
    }

    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = &mut T> + DoubleEndedIterator {
        let allocate = self.allocate;
        self.slots.iter_mut().map(move |slot| slot.materialize_mut(allocate))
    }
}

impl<T> CharacterArrays<Vec<T>> {
    /// Returns the logical length and a stored element without allocating a default array.
    /// A missing element inside the logical length has the variable's default value.
    pub fn element_1d(&self, slot: usize, index: usize) -> (usize, Option<&T>) {
        let slot = &self.slots[slot];
        if let Some(value) = slot.value.get() {
            return (value.len(), value.get(index));
        }
        match slot.shape {
            ArrayShape::Int1D(len) | ArrayShape::Str1D(len) => (len, None),
            _ => unreachable!("a one-dimensional slot must have a length"),
        }
    }
}

impl<T> Index<usize> for CharacterArrays<T> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        let slot = &self.slots[index];
        slot.value.get_or_init(|| (self.allocate)(slot.shape))
    }
}

impl<T> IndexMut<usize> for CharacterArrays<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        let slot = &mut self.slots[index];
        slot.materialize_mut(self.allocate)
    }
}

pub struct CharacterArrayIter<'a, T> {
    slots: std::slice::Iter<'a, ArraySlot<T>>,
    allocate: fn(ArrayShape) -> T,
}

impl<'a, T> Iterator for CharacterArrayIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        self.slots.next().map(|slot| slot.value.get_or_init(|| (self.allocate)(slot.shape)))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.slots.size_hint()
    }
}

impl<T> DoubleEndedIterator for CharacterArrayIter<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.slots.next_back().map(|slot| slot.value.get_or_init(|| (self.allocate)(slot.shape)))
    }
}

impl<T> ExactSizeIterator for CharacterArrayIter<'_, T> {}

impl<'a, T> IntoIterator for &'a CharacterArrays<T> {
    type Item = &'a T;
    type IntoIter = CharacterArrayIter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        CharacterArrayIter { slots: self.slots.iter(), allocate: self.allocate }
    }
}

impl<T: PartialEq> PartialEq for CharacterArrays<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.slots.iter().zip(&other.slots).all(|(a, b)| {
            match (a.value.get(), b.value.get()) {
                (Some(a), Some(b)) => a == b,
                (Some(a), None) => *a == (other.allocate)(b.shape),
                (None, Some(b)) => (self.allocate)(a.shape) == *b,
                (None, None) => a.shape == b.shape,
            }
        })
    }
}

impl<T: Eq> Eq for CharacterArrays<T> {}

impl<T: Serialize> Serialize for CharacterArrays<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.len()))?;
        for slot in &self.slots {
            if let Some(value) = slot.value.get() {
                seq.serialize_element(value)?;
            } else {
                seq.serialize_element(&(self.allocate)(slot.shape))?;
            }
        }
        seq.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for CharacterArrays<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A deserialized slot already has its complete array, including its length.
        let slots = Vec::<T>::deserialize(deserializer)?.into_iter().map(|value| ArraySlot {
            shape: ArrayShape::Int1D(0),
            value: OnceLock::from(value),
        }).collect();
        Ok(Self { slots, allocate: |_| unreachable!("deserialized slots are initialized") })
    }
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
        let data_integer_array = CharacterArrays::new(
            constant.character_int_array_length.iter().copied().map(ArrayShape::Int1D),
            |shape| match shape {
                ArrayShape::Int1D(len) => vec![0; len],
                _ => unreachable!(),
            },
        );
        let data_string_array = CharacterArrays::new(
            constant.character_str_array_length.iter().copied().map(ArrayShape::Str1D),
            |shape| match shape {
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
        let user_def_vars = CharacterArrays::new(
            user_def_chara_defs.iter().filter(|d| d.chara_data).map(ArrayShape::from),
            ArrayShape::allocate_user,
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
        let mut ch = Self::empty(constant, user_def_chara_defs);
        ch.data_integer[VariableCode::NO.slot_index()] = tmpl.no;
        ch.data_string[VariableCode::NAME.slot_index()] = tmpl.name.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::CALLNAME.slot_index()] = tmpl.callname.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::NICKNAME.slot_index()] = tmpl.nickname.as_deref().map(str::to_owned);
        ch.data_string[VariableCode::MASTERNAME.slot_index()] = tmpl.mastername.as_deref().map(str::to_owned);

        for (k, &v) in tmpl.maxbase.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::MAXBASE.slot_index()].get_mut(k) {
                *slot = v;
            }
            if let Some(slot) = ch.data_integer_array[VariableCode::BASE.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.mark.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::MARK.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.exp.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::EXP.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.abl.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::ABL.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.talent.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::TALENT.slot_index()].get_mut(k) {
                *slot = v;
            }
        }

        if replace.relation_def != 0 || !tmpl.relation.is_empty() {
            let rel_arr = &mut ch.data_integer_array[VariableCode::RELATION.slot_index()];
            rel_arr.fill(replace.relation_def);
            for (k, &v) in tmpl.relation.iter() {
                if let Some(slot) = rel_arr.get_mut(k) {
                    *slot = v;
                }
            }
        }

        for (k, &v) in tmpl.cflag.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::CFLAG.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.equip.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::EQUIP.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
        for (k, &v) in tmpl.juel.iter() {
            if let Some(slot) = ch.data_integer_array[VariableCode::JUEL.slot_index()].get_mut(k) {
                *slot = v;
            }
        }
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
            ArrayShape::allocate_user,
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
    fn character_arrays_match_legacy_dense_builtin_json() {
        let mut integers = CharacterArrays::new(
            [ArrayShape::Int1D(3), ArrayShape::Int1D(2), ArrayShape::Int1D(0)],
            |shape| match shape {
                ArrayShape::Int1D(len) => vec![0_i64; len],
                _ => unreachable!(),
            },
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
            |shape| match shape {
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
