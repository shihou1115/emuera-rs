use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

mod filter;
mod xml_pair;

/// The data types supported by EM table columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i64)]
pub enum DtColumnType {
    Int8 = 1,
    Int16 = 2,
    Int32 = 3,
    Int64 = 4,
    Str = 5,
}

impl DtColumnType {
    /// Resolves an EM column type name without regard to ASCII case.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "int8" => Some(Self::Int8),
            "int16" => Some(Self::Int16),
            "int32" => Some(Self::Int32),
            "int64" => Some(Self::Int64),
            "string" => Some(Self::Str),
            _ => None,
        }
    }

    /// Resolves an EM numeric column type code.
    pub fn from_int(value: i64) -> Option<Self> {
        match value {
            1 => Some(Self::Int8),
            2 => Some(Self::Int16),
            3 => Some(Self::Int32),
            4 => Some(Self::Int64),
            5 => Some(Self::Str),
            _ => None,
        }
    }

    /// Returns the EM numeric column type code.
    pub fn to_int(self) -> i64 {
        self as i64
    }

    /// Clamps an integer to the range of the column type.
    pub fn clamp_int(self, value: i64) -> i64 {
        match self {
            Self::Int8 => value.clamp(i8::MIN.into(), i8::MAX.into()),
            Self::Int16 => value.clamp(i16::MIN.into(), i16::MAX.into()),
            Self::Int32 => value.clamp(i32::MIN.into(), i32::MAX.into()),
            Self::Int64 | Self::Str => value,
        }
    }
}

/// A table cell, including an explicit database null.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DtCell {
    Null,
    Int(i64),
    Str(String),
}

/// Column metadata and its default for subsequently inserted rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DtColumnDef {
    /// Column name.
    pub name: String,
    /// Column storage type.
    pub col_type: DtColumnType,
    /// Whether the column accepts nulls.
    pub allow_null: bool,
    /// Whether the column requires distinct values.
    pub unique: bool,
    /// Value used when a newly inserted row omits the column.
    pub default_value: DtCell,
}

/// A failed table operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DtError {
    /// A named column does not exist.
    MissingColumn(String),
    /// The generated ID cannot be edited.
    ReadOnlyId,
    /// The value cannot be stored in this column.
    InvalidType(String),
    /// A row ID or index does not exist.
    MissingRow(i64),
    /// A row is missing a cell defined by its schema.
    MissingCell(String),
    /// A column constraint or the ID range was violated.
    Constraint(String),
    /// A filter or sort expression could not be parsed or evaluated.
    Expression(String),
    /// An XML schema or data document could not be read.
    Xml(String),
}

impl fmt::Display for DtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingColumn(name) => write!(f, "unknown column {name}"),
            Self::ReadOnlyId => f.write_str("the id column is read-only"),
            Self::InvalidType(name) => write!(f, "invalid value type for column {name}"),
            Self::MissingRow(row) => write!(f, "unknown row {row}"),
            Self::MissingCell(name) => write!(f, "missing cell for column {name}"),
            Self::Constraint(message) | Self::Expression(message) | Self::Xml(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for DtError {}

/// A named table with typed columns and generated row identities.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmDataTable {
    name: String,
    columns: Vec<DtColumnDef>,
    rows: Vec<Vec<DtCell>>,
    last_id: i64,
    /// Whether string comparisons distinguish case.
    pub case_sensitive: bool,
}

impl Default for EmDataTable {
    fn default() -> Self {
        Self::new("Table1")
    }
}

impl EmDataTable {
    /// Creates an empty named table with its built-in ID column.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let name = if name.is_empty() {
            "Table1".to_owned()
        } else {
            name
        };
        Self {
            name,
            columns: vec![DtColumnDef {
                name: "id".to_owned(),
                col_type: DtColumnType::Int64,
                allow_null: false,
                unique: true,
                default_value: DtCell::Null,
            }],
            rows: Vec::new(),
            last_id: 0,
            case_sensitive: true,
        }
    }

    /// Returns the name of the table.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns column definitions in storage order.
    pub fn columns(&self) -> &[DtColumnDef] {
        &self.columns
    }

    /// Returns the current number of rows.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Removes all rows while preserving the schema and last generated ID.
    pub fn clear_rows(&mut self) {
        self.rows.clear();
    }

    pub fn set_case_sensitive(&mut self, case_sensitive: bool) {
        self.case_sensitive = case_sensitive;
    }

    pub fn case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    pub fn column_type_int(&self, name: &str) -> Option<i64> {
        self.column_index(name).ok().map(|i| self.columns[i].col_type.to_int())
    }

    pub fn has_row_id(&self, id: i64) -> bool {
        self.row_index(id, true).is_some()
    }

    fn column_index(&self, name: &str) -> Result<usize, DtError> {
        self.columns
            .iter()
            .position(|col| col.name == name)
            .or_else(|| self.columns.iter().position(|col| col.name.eq_ignore_ascii_case(name)))
            .ok_or_else(|| DtError::MissingColumn(name.to_owned()))
    }

    fn writable_column(&self, name: &str) -> Result<usize, DtError> {
        match self.column_index(name)? {
            0 => Err(DtError::ReadOnlyId),
            index => Ok(index),
        }
    }

    fn row_writable_column(&self, name: &str) -> Result<usize, DtError> {
        // C# DataTableRowSetMethod.CheckName rejects exact lowercase "id" while
        // allowing case variants such as "ID" to populate column 0 before uniqueness checks.
        if name == "id" {
            return Err(DtError::ReadOnlyId);
        }
        self.column_index(name)
    }

    /// Adds a nullable column and fills its existing cells with null.
    pub fn add_column(&mut self, name: impl Into<String>, col_type: DtColumnType) -> Result<bool, DtError> {
        self.add_column_with_nullable(name, col_type, true)
    }

    pub fn add_column_with_nullable(
        &mut self,
        name: impl Into<String>,
        col_type: DtColumnType,
        allow_null: bool,
    ) -> Result<bool, DtError> {
        let name = name.into();
        if name.is_empty() {
            return Err(DtError::Constraint("column name cannot be empty".to_owned()));
        }
        if self.column_index(&name).is_ok() {
            return Ok(false);
        }
        if !allow_null && !self.rows.is_empty() {
            return Err(DtError::Constraint(format!(
                "cannot add non-nullable column {name} to non-empty table"
            )));
        }
        self.columns.push(DtColumnDef {
            name,
            col_type,
            allow_null,
            unique: false,
            default_value: DtCell::Null,
        });
        for row in &mut self.rows {
            row.push(DtCell::Null);
        }
        Ok(true)
    }

    /// Removes a named user column and returns the number removed.
    pub fn remove_column(&mut self, name: &str) -> usize {
        let Ok(index) = self.writable_column(name) else {
            return 0;
        };
        self.columns.remove(index);
        for row in &mut self.rows {
            row.remove(index);
        }
        1
    }

    fn coerce(column: &DtColumnDef, value: DtCell) -> Result<DtCell, DtError> {
        match value {
            DtCell::Null => Ok(DtCell::Null),
            DtCell::Int(value) if column.col_type != DtColumnType::Str => {
                Ok(DtCell::Int(column.col_type.clamp_int(value)))
            }
            DtCell::Str(ref text) if column.col_type == DtColumnType::Str => {
                if !text.chars().all(super::xml::is_xml_char) {
                    return Err(DtError::InvalidType(column.name.clone()));
                }
                Ok(value)
            }
            _ => Err(DtError::InvalidType(column.name.clone())),
        }
    }

    /// Sets the typed default used by subsequent inserts.
    pub fn set_column_default(&mut self, col_name: &str, value: DtCell) -> Result<(), DtError> {
        let index = self.writable_column(col_name)?;
        self.columns[index].default_value = Self::coerce(&self.columns[index], value)?;
        Ok(())
    }

    fn row_index(&self, row_or_id: i64, as_id: bool) -> Option<usize> {
        if as_id {
            self.rows.iter().position(|row| row[0] == DtCell::Int(row_or_id))
        } else {
            usize::try_from(row_or_id).ok().filter(|&index| index < self.rows.len())
        }
    }

    fn apply_pairs(&self, row: &mut [DtCell], pairs: &[(String, Option<DtCell>)]) -> Result<(), DtError> {
        for (name, value) in pairs {
            let index = self.row_writable_column(name)?;
            row[index] = Self::coerce(&self.columns[index], value.clone().unwrap_or(DtCell::Null))?;
        }
        Ok(())
    }

    fn validate_row_columns(&self, row: &[DtCell], current_index: Option<usize>, start_column: usize) -> Result<(), DtError> {
        for (index, (column, value)) in self.columns.iter().zip(row).enumerate().skip(start_column) {
            if !column.allow_null && *value == DtCell::Null {
                return Err(DtError::Constraint(format!("{} requires a value", column.name)));
            }
            if column.unique && self.rows.iter().enumerate().any(|(row_index, existing)| {
                Some(row_index) != current_index && filter::compare_cells(&existing[index], value, self.case_sensitive).is_eq()
            }) {
                return Err(DtError::Constraint(format!("{} requires distinct values", column.name)));
            }
        }
        Ok(())
    }

    /// Inserts a row with a strictly increasing, positive generated ID.
    pub fn add_row(&mut self, pairs: &[(String, Option<DtCell>)]) -> Result<i64, DtError> {
        let utc_ticks = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|duration| i64::try_from(duration.as_nanos() / 100).ok())
            .and_then(|ticks| ticks.checked_add(621_355_968_000_000_000))
            .unwrap_or(1);
        let next_id = self.last_id.checked_add(1)
            .ok_or_else(|| DtError::Constraint("row ID range exhausted".to_owned()))?;
        let id = utc_ticks.max(next_id);
        let mut row: Vec<_> = self.columns.iter().map(|col| col.default_value.clone()).collect();
        row[0] = DtCell::Int(id);
        self.apply_pairs(&mut row, pairs)?;
        self.validate_row_columns(&row, None, 0)?;
        let final_id = match row[0] {
            DtCell::Int(n) => n,
            _ => return Err(DtError::Constraint("id requires an integer value".to_owned())),
        };
        self.rows.push(row);
        self.last_id = self.last_id.max(final_id);
        Ok(final_id)
    }

    /// Applies a row update atomically and returns whether the ID existed.
    pub fn set_row_by_id(&mut self, id: i64, pairs: &[(String, Option<DtCell>)]) -> Result<bool, DtError> {
        let Some(index) = self.row_index(id, true) else {
            return Ok(false);
        };
        let mut row = self.rows[index].clone();
        self.apply_pairs(&mut row, pairs)?;
        self.validate_row_columns(&row, Some(index), 0)?;
        let final_id = match row[0] {
            DtCell::Int(n) => n,
            _ => return Err(DtError::Constraint("id requires an integer value".to_owned())),
        };
        self.rows[index] = row;
        self.last_id = self.last_id.max(final_id);
        Ok(true)
    }

    /// Removes a row by generated ID.
    pub fn remove_row_by_id(&mut self, id: i64) -> bool {
        let Some(index) = self.row_index(id, true) else {
            return false;
        };
        self.rows.remove(index);
        true
    }

    /// Reads a cell by row ID or zero-based row index.
    pub fn get_cell(&self, row_or_id: i64, col_name: &str, as_id: bool) -> Result<&DtCell, DtError> {
        let column = self.column_index(col_name)?;
        let index = self.row_index(row_or_id, as_id).ok_or(DtError::MissingRow(row_or_id))?;
        self.rows[index].get(column).ok_or_else(|| DtError::MissingCell(col_name.to_owned()))
    }

    /// Writes a typed cell by row ID or zero-based row index.
    pub fn set_cell(&mut self, row_or_id: i64, col_name: &str, as_id: bool, value: DtCell) -> Result<(), DtError> {
        let column = self.writable_column(col_name)?;
        let index = self.row_index(row_or_id, as_id).ok_or(DtError::MissingRow(row_or_id))?;
        let mut row = self.rows[index].clone();
        let cell = row.get_mut(column).ok_or_else(|| DtError::MissingCell(col_name.to_owned()))?;
        *cell = Self::coerce(&self.columns[column], value)?;
        self.validate_row_columns(&row, Some(index), 1)?;
        self.rows[index] = row;
        Ok(())
    }

    /// Returns IDs of matching rows in the requested sort order.
    pub fn select(&self, filter: &str, sort: &str) -> Result<Vec<i64>, DtError> {
        filter::select(self, filter, sort)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn cell(name: &str, value: DtCell) -> (String, Option<DtCell>) {
        (name.to_owned(), Some(value))
    }

    #[test]
    fn column_types_and_monotonic_rows() {
        for (code, name, min, max) in [
            (1, "INT8", i8::MIN.into(), i8::MAX.into()),
            (2, "int16", i16::MIN.into(), i16::MAX.into()),
            (3, "Int32", i32::MIN.into(), i32::MAX.into()),
            (4, "int64", i64::MIN, i64::MAX),
        ] {
            let typ = DtColumnType::from_name(name).unwrap();
            assert_eq!(DtColumnType::from_int(code), Some(typ));
            assert_eq!(typ.to_int(), code);
            assert_eq!(typ.clamp_int(i64::MIN), min);
            assert_eq!(typ.clamp_int(i64::MAX), max);
        }
        assert_eq!(DtColumnType::from_name("String"), Some(DtColumnType::Str));
        assert_eq!(DtColumnType::from_int(5), Some(DtColumnType::Str));
        assert_eq!(DtColumnType::from_int(0), None);
        assert_eq!(DtColumnType::from_name("bool"), None);

        let mut table = EmDataTable::new("Stats");
        assert_eq!(
            table.columns()[0],
            DtColumnDef {
                name: "id".to_owned(),
                col_type: DtColumnType::Int64,
                allow_null: false,
                unique: true,
                default_value: DtCell::Null,
            }
        );
        let first = table.add_row(&[]).unwrap();
        assert!(first > 0);
        assert!(table.add_column("Level", DtColumnType::Int8).unwrap());
        assert!(!table.add_column("level", DtColumnType::Int16).unwrap());
        assert!(!table.add_column("ID", DtColumnType::Str).unwrap());
        assert_eq!(table.get_cell(0, "LEVEL", false), Ok(&DtCell::Null));
        table.set_column_default("level", DtCell::Int(1000)).unwrap();
        let second = table.add_row(&[]).unwrap();
        let third = table.add_row(&[("Level".to_owned(), None)]).unwrap();
        assert!(first < second && second < third);
        assert_eq!(table.get_cell(second, "Level", true), Ok(&DtCell::Int(127)));
        assert_eq!(table.get_cell(third, "Level", true), Ok(&DtCell::Null));
        assert!(table.set_row_by_id(first, &[cell("Level", DtCell::Int(-500))]).unwrap());
        assert_eq!(table.get_cell(first, "Level", true), Ok(&DtCell::Int(-128)));
        table.set_cell(1, "Level", false, DtCell::Int(5)).unwrap();
        assert_eq!(table.get_cell(second, "Level", true), Ok(&DtCell::Int(5)));
        assert_eq!(
            table.set_row_by_id(second, &[cell("Level", DtCell::Int(1)), cell("id", DtCell::Int(2))]),
            Err(DtError::ReadOnlyId)
        );
        assert_eq!(table.get_cell(second, "Level", true), Ok(&DtCell::Int(5)));
        assert!(matches!(table.set_cell(first, "Level", true, DtCell::Str("5".into())), Err(DtError::InvalidType(_))));
        assert_eq!(table.get_cell(-1, "Level", false), Err(DtError::MissingRow(-1)));
        assert!(matches!(table.get_cell(first, "absent", true), Err(DtError::MissingColumn(_))));
        assert!(!table.set_row_by_id(0, &[]).unwrap());
        assert!(table.remove_row_by_id(first));
        assert!(!table.remove_row_by_id(first));
        assert_eq!(table.remove_column("ID"), 0);
        assert_eq!(table.remove_column("LEVEL"), 1);
        assert_eq!(table.remove_column("LEVEL"), 0);
        assert_eq!(table.row_count(), 2);
        table.clear_rows();
        assert_eq!(table.row_count(), 0);
        assert!(table.add_row(&[]).unwrap() > third);
    }

    #[test]
    fn select_expressions_and_sort() {
        let mut table = EmDataTable::new("Stats");
        table.add_column("Value", DtColumnType::Int16).unwrap();
        table.add_column("Display name", DtColumnType::Str).unwrap();
        let null = table.add_row(&[]).unwrap();
        let lower = table.add_row(&[
            cell("Value", DtCell::Int(10)),
            cell("Display name", DtCell::Str("a%*'b".into())),
        ]).unwrap();
        let upper = table.add_row(&[
            cell("Value", DtCell::Int(10)),
            cell("Display name", DtCell::Str("A%*'b".into())),
        ]).unwrap();
        let tiny = table.add_row(&[cell("Value", DtCell::Int(1))]).unwrap();
        assert!(table.case_sensitive);
        assert_eq!(table.select("", "Value, [Display name] ASC"), Ok(vec![null, tiny, upper, lower]));
        assert_eq!(table.select("", "Value DESC, id DESC"), Ok(vec![upper, lower, tiny, null]));
        assert_eq!(
            table.select("Value >= 5 AND -(-Value + 2 * 3 % 5) = 9 AND Value / 4 = 2.5", "id"),
            Ok(vec![lower, upper])
        );
        assert_eq!(table.select("Value = +1 OR FALSE AND TRUE", ""), Ok(vec![tiny]));
        assert_eq!(table.select("Value <> 10 AND Value != 2 AND Value < 2 AND Value <= 1", ""), Ok(vec![tiny]));
        assert_eq!(table.select("[Display name] LIKE '*[%][*]''b'", ""), Ok(vec![lower, upper]));
        assert_eq!(table.select("[Display name] NOT LIKE 'A%'", ""), Ok(vec![lower]));
        assert_eq!(table.select("Value IN (1, 5)", ""), Ok(vec![tiny]));
        assert_eq!(table.select("Value NOT IN (1, 2)", ""), Ok(vec![lower, upper]));
        assert_eq!(table.select("[Display name] = 'a%*''b'", ""), Ok(vec![lower]));
        table.case_sensitive = false;
        assert_eq!(table.select("[Display name] IN ('a%*''b')", ""), Ok(vec![lower, upper]));
        assert_eq!(table.select("[Display name] LIKE 'a%'", ""), Ok(vec![lower, upper]));
        assert_eq!(table.select("Value = 10", "[Display name] ASC"), Ok(vec![lower, upper]));
        assert!(matches!(table.select("missing = 1", ""), Err(DtError::MissingColumn(_))));
        assert!(matches!(table.select("Value IN ()", ""), Err(DtError::Expression(_))));
        assert!(matches!(table.select("", "Value sideways"), Err(DtError::Expression(_))));
    }

    #[test]
    fn null_logic() {
        let mut table = EmDataTable::default();
        let id = table.add_row(&[]).unwrap();
        for expr in [
            "NULL = 1", "NULL <> 1", "NOT (NULL = 1)", "NULL NOT IN (1, 2)",
            "2 NOT IN (1, NULL)", "FALSE AND NULL", "NULL AND FALSE", "FALSE OR NULL",
            "NULL IS NOT NULL",
        ] {
            assert_eq!(table.select(expr, ""), Ok(vec![]), "{expr}");
        }
        for expr in [
            "NULL IS NULL", "TRUE OR NULL", "NULL OR TRUE", "NOT (FALSE AND NULL)",
            "NOT (NULL AND FALSE)", "(NULL + 2) IS NULL", "1 IN (NULL, 1)",
        ] {
            assert_eq!(table.select(expr, ""), Ok(vec![id]), "{expr}");
        }
    }

    #[test]
    fn xml_pair_roundtrip_and_dotnet_fixture() {
        let mut table = EmDataTable::new("Stats data");
        table.case_sensitive = false;
        table.add_column("int8", DtColumnType::Int8).unwrap();
        table.add_column("int16", DtColumnType::Int16).unwrap();
        table.add_column("int32", DtColumnType::Int32).unwrap();
        table.add_column("int64", DtColumnType::Int64).unwrap();
        table.add_column("String value_x0000_", DtColumnType::Str).unwrap();
        table.set_column_default("int8", DtCell::Int(7)).unwrap();
        let id = table.add_row(&[cell("String value_x0000_", DtCell::Str("a<&>\r\n".into()))]).unwrap();
        let whitespace = table.add_row(&[cell("String value_x0000_", DtCell::Str(" ".into()))]).unwrap();
        let (schema, data) = table.to_xml_pair();
        assert!(schema.starts_with("<xs:schema id=\"NewDataSet\" xmlns=\"\" xmlns:xs="));
        assert!(schema.contains("msdata:CaseSensitive=\"false\""));
        assert!(schema.contains("<xs:element name=\"id\" type=\"xs:long\" />"));
        for type_name in ["byte", "short", "int", "long", "string"] {
            assert!(schema.contains(&format!("type=\"xs:{type_name}\"")));
        }
        assert!(data.starts_with("<DocumentElement><Stats_x0020_data>"));
        assert!(!data.contains("<int16>"));
        assert!(data.contains("a&lt;&amp;&gt;&#xD;\n"));
        let mut restored = EmDataTable::from_xml_pair("Stats data", &schema, &data).unwrap();
        assert!(!restored.case_sensitive);
        assert_eq!(restored.columns(), table.columns());
        assert_eq!(restored.get_cell(id, "int16", true), Ok(&DtCell::Null));
        assert_eq!(restored.get_cell(id, "String value_x0000_", true), table.get_cell(id, "String value_x0000_", true));
        assert_eq!(restored.get_cell(whitespace, "String value_x0000_", true), Ok(&DtCell::Str(" ".into())));
        assert!(data.contains("xml:space=\"preserve\""));
        assert!(restored.add_row(&[]).unwrap() > whitespace);

        let mut unicode = EmDataTable::new("日本🎲");
        unicode.add_column("数字🎲_x0001F3B2_", DtColumnType::Int64).unwrap();
        let (schema, data) = unicode.to_xml_pair();
        assert!(schema.contains("_x0001F3B2_"));
        assert_eq!(EmDataTable::from_xml_pair("日本🎲", &schema, &data).unwrap().columns(), unicode.columns());

        let fixture_schema = r#"
            <xs:schema id="NewDataSet" xmlns="" xmlns:xs="http://www.w3.org/2001/XMLSchema"
                xmlns:msdata="urn:schemas-microsoft-com:xml-msdata">
              <xs:element name="NewDataSet" msdata:IsDataSet="true" msdata:MainDataTable="Stats">
                <xs:complexType><xs:choice minOccurs="0" maxOccurs="unbounded">
                  <xs:element name="Stats">
                    <xs:complexType><xs:sequence>
                      <xs:element name="id" type="xs:long" />
                      <xs:element name="Optional" type="xs:string" minOccurs="0" />
                    </xs:sequence></xs:complexType>
                  </xs:element>
                </xs:choice></xs:complexType>
                <xs:unique name="Constraint1" msdata:PrimaryKey="true">
                  <xs:selector xpath=".//Stats" /><xs:field xpath="id" />
                </xs:unique>
              </xs:element>
            </xs:schema>"#;
        let fixture_data = "<NewDataSet><Stats><id>8000000000000000000</id></Stats></NewDataSet>";
        let mut table = EmDataTable::from_xml_pair("Stats", fixture_schema, fixture_data).unwrap();
        assert!(table.case_sensitive);
        assert_eq!(table.get_cell(0, "Optional", false), Ok(&DtCell::Null));
        assert_eq!(table.add_row(&[]), Ok(8_000_000_000_000_000_001));
        assert!(matches!(
            EmDataTable::from_xml_pair("Stats", fixture_schema, "<NewDataSet><Stats><id>1</id></Stats><Stats><id>1</id></Stats></NewDataSet>"),
            Err(DtError::Constraint(_))
        ));
    }

    #[test]
    fn column_constraints_and_empty_table_name() {
        let mut table = EmDataTable::new("");
        assert_eq!(table.name(), "Table1");
        assert!(matches!(table.add_column("", DtColumnType::Str), Err(DtError::Constraint(_))));
        assert!(table.add_column_with_nullable("Required", DtColumnType::Int32, false).unwrap());
        table.set_column_default("Required", DtCell::Int(3)).unwrap();
        let id = table.add_row(&[]).unwrap();
        // A NOT NULL column cannot be back-filled with nulls into existing rows.
        assert!(matches!(
            table.add_column_with_nullable("Late", DtColumnType::Int32, false),
            Err(DtError::Constraint(_))
        ));
        assert_eq!(table.columns().len(), 2);
        assert!(table.add_column_with_nullable("LateNullable", DtColumnType::Int32, true).unwrap());

        // An unnamed table still serializes and round-trips under the same (empty) save key.
        let (schema, data) = table.to_xml_pair();
        assert!(schema.contains("name=\"Table1\""));
        let restored = EmDataTable::from_xml_pair("", &schema, &data).unwrap();
        assert_eq!(restored.columns(), table.columns());
        assert_eq!(restored.get_cell(id, "Required", true), Ok(&DtCell::Int(3)));
    }

    #[test]
    fn xml_import_uses_column_defaults_for_missing_cells_and_explicit_nil_for_null() {
        let schema = r#"
            <xs:schema id="NewDataSet" xmlns="" xmlns:xs="http://www.w3.org/2001/XMLSchema"
                xmlns:msdata="urn:schemas-microsoft-com:xml-msdata">
              <xs:element name="NewDataSet" msdata:IsDataSet="true" msdata:MainDataTable="T">
                <xs:complexType><xs:choice minOccurs="0" maxOccurs="unbounded">
                  <xs:element name="T">
                    <xs:complexType><xs:sequence>
                      <xs:element name="ID" type="xs:long" />
                      <xs:element name="Level" type="xs:int" default="5" minOccurs="0" />
                    </xs:sequence></xs:complexType>
                  </xs:element>
                </xs:choice></xs:complexType>
              </xs:element>
            </xs:schema>"#;
        let data = concat!(
            "<NewDataSet xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">",
            "<T><ID>1</ID></T>",
            "<T><ID>2</ID><Level xsi:nil=\"true\" /></T>",
            "<T><ID>3</ID><Level>9</Level></T>",
            "</NewDataSet>"
        );
        let table = EmDataTable::from_xml_pair("T", schema, data).unwrap();
        assert_eq!(table.columns().len(), 2, "upper-case ID is the built-in id column");
        assert_eq!(table.get_cell(1, "Level", true), Ok(&DtCell::Int(5)));
        assert_eq!(table.get_cell(2, "Level", true), Ok(&DtCell::Null));
        assert_eq!(table.get_cell(3, "Level", true), Ok(&DtCell::Int(9)));
    }

    #[test]
    fn legacy_empty_name_zero_row_xml_restores_columns() {
        let schema = |column: &str| format!(r#"
            <xs:schema id="NewDataSet" xmlns="" xmlns:xs="http://www.w3.org/2001/XMLSchema"
                xmlns:msdata="urn:schemas-microsoft-com:xml-msdata">
              <xs:element name="NewDataSet" msdata:IsDataSet="true" msdata:MainDataTable="" msdata:UseCurrentLocale="true">
                <xs:complexType><xs:choice minOccurs="0" maxOccurs="unbounded">
                  <xs:element name="">
                    <xs:complexType><xs:sequence>
                      <xs:element name="id" type="xs:long" />
                      <xs:element name="{column}" type="xs:int" minOccurs="0" />
                    </xs:sequence></xs:complexType>
                  </xs:element>
                </xs:choice></xs:complexType>
              </xs:element>
            </xs:schema>"#);
        let table = EmDataTable::from_xml_pair("", &schema("Level"), "<DocumentElement/>").unwrap();
        assert_eq!(table.columns().len(), 2);
        assert_eq!(table.columns()[1].name, "Level");
        assert_eq!(table.row_count(), 0);
        // A named table never matches an empty-named schema element.
        assert!(EmDataTable::from_xml_pair("Other", &schema("Level"), "<DocumentElement/>").is_err());
        // Empty column names are still rejected.
        assert!(matches!(
            EmDataTable::from_xml_pair("", &schema(""), "<DocumentElement/>"),
            Err(DtError::Xml(_))
        ));
    }

    #[test]
    fn row_add_and_set_allow_explicit_uppercase_id_with_constraints() {
        let mut table = EmDataTable::new("Tokens");
        table.add_column("Count", DtColumnType::Int32).unwrap();

        assert_eq!(table.add_row(&[cell("id", DtCell::Int(10))]), Err(DtError::ReadOnlyId));
        assert_eq!(table.row_count(), 0);

        let custom_id = 9_000_000_000_000_000_123i64;
        assert_eq!(
            table.add_row(&[cell("ID", DtCell::Int(custom_id)), cell("Count", DtCell::Int(4))]),
            Ok(custom_id)
        );
        assert_eq!(table.get_cell(custom_id, "Count", true), Ok(&DtCell::Int(4)));
        assert_eq!(table.get_cell(0, "id", false), Ok(&DtCell::Int(custom_id)));

        assert!(matches!(
            table.add_row(&[cell("ID", DtCell::Int(custom_id))]),
            Err(DtError::Constraint(_))
        ));
        assert!(matches!(
            table.add_row(&[("ID".to_owned(), None)]),
            Err(DtError::Constraint(_))
        ));
        assert!(matches!(
            table.add_row(&[cell("ID", DtCell::Str("bad".into()))]),
            Err(DtError::InvalidType(_))
        ));

        let next_auto = table.add_row(&[cell("Count", DtCell::Int(7))]).unwrap();
        assert!(next_auto > custom_id);

        assert_eq!(
            table.set_row_by_id(next_auto, &[cell("id", DtCell::Int(42))]),
            Err(DtError::ReadOnlyId)
        );
        assert!(matches!(
            table.set_row_by_id(next_auto, &[cell("ID", DtCell::Int(custom_id))]),
            Err(DtError::Constraint(_))
        ));
        let updated_id = next_auto + 10;
        assert_eq!(
            table.set_row_by_id(next_auto, &[cell("ID", DtCell::Int(updated_id))]),
            Ok(true)
        );
        assert_eq!(table.get_cell(updated_id, "Count", true), Ok(&DtCell::Int(7)));
        assert!(!table.has_row_id(next_auto));

        assert_eq!(table.set_cell(updated_id, "ID", true, DtCell::Int(99)), Err(DtError::ReadOnlyId));
    }
}
