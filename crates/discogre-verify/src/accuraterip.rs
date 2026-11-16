use crate::VerifyResult;

pub fn compute_crc_v1(_samples: &[i16], _track_number: u32, _total_tracks: u32) -> u32 {
    todo!("Phase 1 : CRC AccurateRip v1")
}

pub fn compute_crc_v2(_samples: &[i16], _track_number: u32, _total_tracks: u32) -> u32 {
    todo!("Phase 1 : CRC AccurateRip v2")
}

pub async fn verify_disc(
    _disc_id1: u32,
    _disc_id2: u32,
    _cddb_disc_id: u32,
    _track_crcs: &[(u32, u32)],
    _track_count: u32,
) -> Vec<VerifyResult> {
    todo!("Phase 1 : requête HTTP AccurateRip + parsing réponse binaire")
}
