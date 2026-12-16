use emuera_core::{
    Config, DiagnosticSink, LexicalAnalyzer, RenameMap, StringStream,
};
use std::path::Path;

use super::*;

#[cfg(test)]
mod var_ext_tests {
    use super::*;

    #[test]
    fn csv_integers_parse_like_the_lexer() {
        fn by_lexer(raw: &str) -> Option<i64> {
            let mut st = StringStream::new(raw);
            let mut sign = 1i64;
            if st.current() == '+' {
                st.shift_next();
            } else if st.current() == '-' {
                sign = -1;
                st.shift_next();
            }
            if !st.current().is_ascii_digit() {
                return None;
            }
            LexicalAnalyzer::read_int64(&mut st, false).ok().map(|v| v.wrapping_mul(sign))
        }
        for raw in [
            "", "+", "-", "0", "7", "-12", "+34", "0012", "12abc", "5 ", "12 34", "1e3", "2E2", "3p2", "5e",
            "0x1F", "-0x10", "0b101", "0b102", "00x5", "0e5", "9223372036854775807", "9223372036854775808",
            "-9223372036854775808", "99999999999999999999", "１２", "12３", "x12", " 12", "-+1", "1.5",
        ] {
            assert_eq!(try_csv_int64(raw), by_lexer(raw), "{raw:?}");
        }
    }

    #[test]
    fn loads_optional_sorted_varext_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("varext-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let config = Config::default();
        let mut diagnostics = DiagnosticSink::default();
        let constants = ConstantData::load_data(&root.join("missing"), &config, &mut diagnostics)
            .unwrap();
        assert_eq!(constants.var_ext, VarExtConfig::default());
        std::fs::write(root.join("VarExtZ.csv"), "global_maps, Z, first, FIRST\n").unwrap();
        std::fs::write(root.join("Other.csv"), "GLOBAL_MAPS, ignored\n").unwrap();
        std::fs::write(
            root.join("varextA.CSV"),
            "\u{feff} ; comment\r\n\r\n global_maps, first, , second\n\
             SAVE_MAPS, slot\nSTATIC_MAPS, cache\nGLOBAL_XMLS, xml\nSAVE_XMLS, slot\n\
             STATIC_XMLS, cache\nGLOBAL_DTS, DT_TEST\nSAVE_DTS, slot\nSTATIC_DTS, cache\nUNKNOWN, ignored",
        )
        .unwrap();
        let constants = ConstantData::load_data(&root, &config, &mut diagnostics).unwrap();
        for name in ["VarExtZ.csv", "Other.csv", "varextA.CSV"] {
            std::fs::remove_file(root.join(name)).unwrap();
        }
        std::fs::remove_dir(&root).unwrap();
        let cfg = constants.var_ext;
        assert_eq!(cfg.global_maps, ["first", "second", "Z", "FIRST"]);
        assert!(!cfg.is_global_map("First"));
        assert!(cfg.is_global_map(" first "));
        assert!(cfg.is_save_map("slot") && cfg.is_static_map("cache"));
        assert!(cfg.is_global_xml("xml") && cfg.is_save_xml("slot") && cfg.is_static_xml("cache"));
        assert!(cfg.is_global_dt("DT_TEST") && cfg.is_save_dt("slot") && cfg.is_static_dt("cache"));
        assert_eq!(diagnostics.warnings().len(), 1);
        assert!(diagnostics.warnings()[0].message.contains("UNKNOWN"));
    }

    #[test]
    fn loads_character_csv_with_optional_rename_expansion() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("chara-rename-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ABL.CSV"), "0,スキル1\n").unwrap();
        std::fs::write(root.join("_Rename.csv"), "401,スキル:ディア\n").unwrap();
        std::fs::write(
            root.join("Chara0.csv"),
            "番号,0\n名前,ピクシー\n能力,0,[[スキル:ディア]]\n",
        )
        .unwrap();

        let config = Config::default();
        let mut diag = DiagnosticSink::default();
        let rename = RenameMap::load_from_file(&root.join("_Rename.csv"), config.use_language).unwrap();

        let without_rename = ConstantData::load_data(&root, &config, &mut diag).unwrap();
        assert_eq!(without_rename.character_templates[0].abl.get(&0), Some(&1));

        let with_rename = ConstantData::load_data_with_rename(&root, &config, Some(&rename), &mut diag).unwrap();
        assert_eq!(with_rename.character_templates[0].abl.get(&0), Some(&401));

        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
mod compact_template_tests {
    use super::*;

    #[test]
    fn character_template_size_and_compact_map() {
        assert!(
            std::mem::size_of::<CharacterTemplate>() <= 256,
            "CharacterTemplate size {} exceeded 256 bytes",
            std::mem::size_of::<CharacterTemplate>()
        );

        let empty = CompactIndexMap::<i64>::new();
        assert!(empty.is_empty());
        assert_eq!(empty.get(&0), None);
        assert_eq!(empty.iter().count(), 0);

        let mut builder = IndexMapBuilder::default();
        assert!(!builder.insert(0, 10));
        assert!(!builder.insert(5, 50));
        assert!(!builder.insert(2, 20)); // out-of-order insert
        assert!(builder.insert(5, 99)); // duplicate overwrite (last-wins)
        assert!(builder.insert(0, 11)); // overwrite first element

        let map = builder.finish();
        assert_eq!(map.len(), 3);
        assert_eq!(map.get(&0), Some(&11));
        assert_eq!(map.get(&2), Some(&20));
        assert_eq!(map.get(&5), Some(&99));
        assert_eq!(map.get(&3), None);
        let collected: Vec<(usize, i64)> = map.iter().map(|(k, &v)| (k, v)).collect();
        assert_eq!(collected, vec![(0, 11), (2, 20), (5, 99)]);
    }
}
