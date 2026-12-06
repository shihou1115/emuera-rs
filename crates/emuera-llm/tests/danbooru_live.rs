//! Live check against danbooru.donmai.us. Run with `cargo test -p emuera-llm --test danbooru_live -- --ignored --nocapture`.

use emuera_llm::{DanbooruClient, exact_candidate, translated_candidate};

#[tokio::test]
#[ignore]
async fn live_lookup() {
    let client = DanbooruClient::new().unwrap();
    for name in ["八雲藍", "玉藻の前", "久慈川りせ", "橙", "タマモ", "ピクシー", "ジャックフロスト"] {
        let found = client.search_characters(name).await.unwrap();
        println!("{name}: {:?}", found.iter().take(5).map(|c| (&c.tag, c.post_count, &c.matched_name)).collect::<Vec<_>>());
        if let Some(best) = exact_candidate(name, "", &found) {
            let appearance = client.fetch_appearance(&best.tag).await.unwrap();
            println!("  -> {}", appearance.prompt_tags());
        }
    }
    for (query, exact, copyright) in [
        ("pixie", false, "shin_megami_tensei"), ("jack_frost", false, "megami_tensei"), ("alice_(megami_tensei)", true, "megami_tensei"),
        ("lilith", false, "shin_megami_tensei"), ("kujikawa_rise", false, "persona_4"), ("nekomata", false, "megami_tensei"),
    ] {
        let found = client.search_characters(query).await.unwrap();
        let hit = translated_candidate(query, exact, true, copyright, &found).map(|c| c.tag.clone());
        println!("{query} [{copyright}]: {:?} => {hit:?}", found.iter().take(6).map(|c| (&c.tag, c.post_count)).collect::<Vec<_>>());
    }
}
