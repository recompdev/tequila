use larp_shader::emit;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap());
    use emit::validator::Validator;
    let mut validator = Validator::load(Validator::default_path().as_deref()).unwrap();
    let mut failed = false;
    use emit::hdr_join::*;
    // Native pack's descriptor heap and raw short-address arena.
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    assert_eq!(emit::heap_view_slot(), 606_783);
    let mut passed = 0;
    let mut missed = 0;
    let corpus = dir.join("tq-corpus");
    for h in LUT_BAKERS.iter().chain(CALIBRATION) {
        assert!(corpus.join(format!("{h:016x}.dxbc")).is_file(), "missing required shader fixture {h:016x}");
    }
    let hdr = dir.join("tq-dxil");
    std::fs::create_dir_all(&hdr).unwrap();
    for h in PROGRAMS.iter().chain(BLITS).chain(LUT_BAKERS).chain(UI_BLITS).chain(CALIBRATION)
        .chain(SCREENSHOTS).chain(UI_BLURS).chain(LATE_COMPOSITES).chain(BILATERAL_GRIDS)
        .copied().chain(FOOTAGE.iter().map(|e| e.0)) {
        let Ok(blob) = std::fs::read(corpus.join(format!("{h:016x}.dxbc"))) else {
            eprintln!("missing {h:016x}"); missed+=1; continue;
        };
        assert_eq!(&blake3::hash(&blob).as_bytes()[..8], &h.to_be_bytes());
        eprintln!("testing {h:016x}");
        assert!(emit::hdr_join::needs_layer_constants(h));
        let result = match emit::translate(&blob) {
            Ok(s) => s,
            Err(e) => { eprintln!("{h:016x} translation failed {e}"); failed=true; continue; }
        };
        eprintln!("stage {:?} root {}",result.stage, result.root_dwords());
        if emit::hdr_join::LUT_BAKERS.contains(&h) {
            println!("table slots {:?}, root SRVs {:?}, CBVs {:?}, packed {}", result.slot_views, result.root_srvs, result.root_cbvs, result.packed_shifts);
            assert!(result.promoted_cbvs.is_empty() && result.promoted_srvs.is_empty()
                && result.promoted_table_srvs.is_empty() && result.promoted_table_uavs.is_empty());
            assert_eq!(result.slot_views, [(1, 1)], "only the output texture may require a descriptor");
        } else if CALIBRATION.contains(&h) {
            println!("calibration slots {:?}", result.slot_views);
            assert!(!result.slot_views.iter().any(|&(_, entry)| entry == 0));
        }
        let mut dxil = result.dxil;
        println!("{h:016x} {} bytes", dxil.len());
        if let Err(e) = validator.validate(&mut dxil) {
            eprintln!("{h:016x} validation failed {e}");
            failed = true;
        } else {
            println!("{h:016x} validation passed"); passed+=1;
        }
        std::fs::write(hdr.join(format!("{h:016x}.dxil")), &dxil).unwrap();
        if LUT_BAKERS.contains(&h) || UI_BLITS.contains(&h) {
            std::fs::write(dir.join(format!("lut-{h:016x}.dxil")), dxil).unwrap();
        }
    }
    println!("{passed} passed, {missed} unavailable");
    assert!(!failed);
}
