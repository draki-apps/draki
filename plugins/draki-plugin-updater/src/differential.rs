use serde::{Deserialize, Serialize};
use updater_plus::{ByteRange, DownloadPlan, PlanOperation};

use crate::UpdaterError;

/// Summary of a completed update download and installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallSummary {
    pub used_differential: bool,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub reused_bytes: u64,
}

/// Converts every [`PlanOperation::Download`] in `plan` into an inclusive [`ByteRange`].
pub fn plan_download_ranges(plan: &DownloadPlan) -> Result<Vec<ByteRange>, UpdaterError> {
    let mut ranges = Vec::with_capacity(plan.range_count());
    for op in &plan.operations {
        if let PlanOperation::Download { offset, length } = *op {
            let range = ByteRange::from_offset_len(offset, length)
                .map_err(|err| UpdaterError::DifferentialFailed(err.to_string()))?;
            ranges.push(range);
        }
    }
    Ok(ranges)
}

/// Reassembles the target artifact bytes by combining unchanged local spans from `old_bytes`
/// with freshly fetched byte slices in `downloaded_ranges` according to `plan`.
pub fn reconstruct_artifact(
    old_bytes: &[u8],
    plan: &DownloadPlan,
    downloaded_ranges: &[Vec<u8>],
) -> Result<Vec<u8>, UpdaterError> {
    reconstruct_artifact_limited(
        old_bytes,
        plan,
        downloaded_ranges,
        crate::DEFAULT_MAX_ARTIFACT_BYTES,
    )
}

/// Like [`reconstruct_artifact`], but rejects `plan.total_size` above `max_artifact_bytes`
/// before allocating the output buffer.
pub fn reconstruct_artifact_limited(
    old_bytes: &[u8],
    plan: &DownloadPlan,
    downloaded_ranges: &[Vec<u8>],
    max_artifact_bytes: u64,
) -> Result<Vec<u8>, UpdaterError> {
    if plan.total_size > max_artifact_bytes {
        return Err(UpdaterError::DifferentialFailed(format!(
            "refusing to reconstruct artifact of {} bytes; limit is {max_artifact_bytes}",
            plan.total_size
        )));
    }
    validate_reconstruction_inputs(old_bytes, plan, downloaded_ranges)?;

    let total_len = usize::try_from(plan.total_size).map_err(|_| {
        UpdaterError::DifferentialFailed(format!(
            "reconstructed artifact size {} exceeds addressable memory",
            plan.total_size
        ))
    })?;

    let mut out = Vec::with_capacity(total_len);
    let mut range_idx = 0usize;
    for op in &plan.operations {
        match *op {
            PlanOperation::Copy {
                old_offset, length, ..
            } => {
                let start = old_offset as usize;
                let end = start + length as usize;
                out.extend_from_slice(&old_bytes[start..end]);
            }
            PlanOperation::Download { .. } => {
                out.extend_from_slice(&downloaded_ranges[range_idx]);
                range_idx += 1;
            }
        }
    }
    Ok(out)
}

fn validate_reconstruction_inputs(
    old_bytes: &[u8],
    plan: &DownloadPlan,
    downloaded_ranges: &[Vec<u8>],
) -> Result<(), UpdaterError> {
    let expected_ranges = plan.range_count();
    if downloaded_ranges.len() != expected_ranges {
        return Err(UpdaterError::DifferentialFailed(format!(
            "downloaded range count mismatch: expected {expected_ranges}, got {}",
            downloaded_ranges.len()
        )));
    }

    let old_len = old_bytes.len() as u64;
    let mut cursor = 0u64;
    let mut range_idx = 0usize;

    for (op_idx, op) in plan.operations.iter().enumerate() {
        match *op {
            PlanOperation::Copy {
                old_offset,
                new_offset,
                length,
            } => {
                if new_offset != cursor {
                    return Err(UpdaterError::DifferentialFailed(format!(
                        "copy operation {op_idx} at new_offset {new_offset} does not match expected cursor {cursor}"
                    )));
                }
                let old_end = old_offset.checked_add(length).ok_or_else(|| {
                    UpdaterError::DifferentialFailed(format!(
                        "copy operation {op_idx} offset {old_offset} + length {length} overflows u64"
                    ))
                })?;
                if old_end > old_len {
                    return Err(UpdaterError::DifferentialFailed(format!(
                        "copy operation {op_idx} span [{old_offset}..{old_end}) exceeds local baseline length {old_len}"
                    )));
                }
                cursor = cursor.checked_add(length).ok_or_else(|| {
                    UpdaterError::DifferentialFailed(format!(
                        "copy operation {op_idx} advances output cursor past u64::MAX"
                    ))
                })?;
            }
            PlanOperation::Download { offset, length } => {
                if offset != cursor {
                    return Err(UpdaterError::DifferentialFailed(format!(
                        "download operation {op_idx} at offset {offset} does not match expected cursor {cursor}"
                    )));
                }
                let chunk_len = downloaded_ranges[range_idx].len() as u64;
                if chunk_len != length {
                    return Err(UpdaterError::DifferentialFailed(format!(
                        "downloaded range {range_idx} length mismatch: expected {length} bytes, got {chunk_len} bytes"
                    )));
                }
                range_idx += 1;
                cursor = cursor.checked_add(length).ok_or_else(|| {
                    UpdaterError::DifferentialFailed(format!(
                        "download operation {op_idx} advances output cursor past u64::MAX"
                    ))
                })?;
            }
        }
    }

    if cursor != plan.total_size {
        return Err(UpdaterError::DifferentialFailed(format!(
            "plan operations cover {cursor} bytes, expected total_size {}",
            plan.total_size
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_download_ranges_converts_downloads_and_rejects_invalid_spans() {
        let mixed_plan = DownloadPlan {
            operations: vec![
                PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 100,
                },
                PlanOperation::Download {
                    offset: 100,
                    length: 50,
                },
                PlanOperation::Copy {
                    old_offset: 150,
                    new_offset: 150,
                    length: 150,
                },
                PlanOperation::Download {
                    offset: 300,
                    length: 1,
                },
            ],
            total_size: 301,
            reused_bytes: 250,
            download_bytes: 51,
        };
        assert_eq!(
            plan_download_ranges(&mixed_plan).unwrap(),
            vec![
                ByteRange {
                    start: 100,
                    end: 149
                },
                ByteRange {
                    start: 300,
                    end: 300
                },
            ]
        );

        let empty_plan = DownloadPlan {
            operations: vec![],
            total_size: 0,
            reused_bytes: 0,
            download_bytes: 0,
        };
        assert!(plan_download_ranges(&empty_plan).unwrap().is_empty());

        let copy_only_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: 0,
                new_offset: 0,
                length: 16,
            }],
            total_size: 16,
            reused_bytes: 16,
            download_bytes: 0,
        };
        assert!(plan_download_ranges(&copy_only_plan).unwrap().is_empty());

        // Valid upper-bound 1-byte inclusive range at u64::MAX.
        let max_boundary_plan = DownloadPlan {
            operations: vec![PlanOperation::Download {
                offset: u64::MAX,
                length: 1,
            }],
            total_size: 1,
            reused_bytes: 0,
            download_bytes: 1,
        };
        assert_eq!(
            plan_download_ranges(&max_boundary_plan).unwrap(),
            vec![ByteRange {
                start: u64::MAX,
                end: u64::MAX,
            }]
        );

        // Zero-length Download after a valid Download must still be rejected.
        let zero_len_plan = DownloadPlan {
            operations: vec![
                PlanOperation::Download {
                    offset: 0,
                    length: 10,
                },
                PlanOperation::Download {
                    offset: 10,
                    length: 0,
                },
            ],
            total_size: 10,
            reused_bytes: 0,
            download_bytes: 10,
        };
        assert!(matches!(
            plan_download_ranges(&zero_len_plan),
            Err(UpdaterError::DifferentialFailed(ref msg)) if !msg.is_empty()
        ));

        let overflow_plan = DownloadPlan {
            operations: vec![PlanOperation::Download {
                offset: u64::MAX,
                length: 2,
            }],
            total_size: 2,
            reused_bytes: 0,
            download_bytes: 2,
        };
        assert!(matches!(
            plan_download_ranges(&overflow_plan),
            Err(UpdaterError::DifferentialFailed(ref msg)) if !msg.is_empty()
        ));
    }

    #[test]
    fn reconstruct_artifact_assembles_exact_bytes_and_rejects_boundary_violations() {
        let old_bytes = b"HEADER--UNCHANGED--TAIL".to_vec();
        let valid_plan = DownloadPlan {
            operations: vec![
                PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 8,
                },
                PlanOperation::Download {
                    offset: 8,
                    length: 5,
                },
                PlanOperation::Copy {
                    old_offset: 19,
                    new_offset: 13,
                    length: 4,
                },
            ],
            total_size: 17,
            reused_bytes: 12,
            download_bytes: 5,
        };

        let reconstructed =
            reconstruct_artifact(&old_bytes, &valid_plan, &[b"PATCH".to_vec()]).unwrap();
        assert_eq!(reconstructed, b"HEADER--PATCHTAIL");

        // Multi-range interleaved plan with duplicate and out-of-order Copy spans (FastCDC dedup).
        let multi_plan = DownloadPlan {
            operations: vec![
                PlanOperation::Download {
                    offset: 0,
                    length: 3,
                },
                PlanOperation::Copy {
                    old_offset: 19,
                    new_offset: 3,
                    length: 4,
                },
                PlanOperation::Download {
                    offset: 7,
                    length: 2,
                },
                PlanOperation::Copy {
                    old_offset: 19,
                    new_offset: 9,
                    length: 4,
                },
            ],
            total_size: 13,
            reused_bytes: 8,
            download_bytes: 5,
        };
        assert_eq!(
            reconstruct_artifact(&old_bytes, &multi_plan, &[b"ABC".to_vec(), b"DE".to_vec()])
                .unwrap(),
            b"ABCTAILDETAIL"
        );

        // Empty artifact plan (0 operations, 0 total_size).
        let empty_plan = DownloadPlan {
            operations: vec![],
            total_size: 0,
            reused_bytes: 0,
            download_bytes: 0,
        };
        assert_eq!(
            reconstruct_artifact(&[], &empty_plan, &[]).unwrap(),
            Vec::<u8>::new()
        );

        // Range count mismatch: too few and too many ranges.
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &valid_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("range count mismatch")
        ));
        assert!(matches!(
            reconstruct_artifact(
                &old_bytes,
                &valid_plan,
                &[b"PATCH".to_vec(), b"EXTRA".to_vec()]
            ),
            Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("range count mismatch")
        ));

        // Short and oversized downloaded range chunks.
        for bad_chunk in [b"PAT".to_vec(), b"PATCH!".to_vec()] {
            assert!(matches!(
                reconstruct_artifact(&old_bytes, &valid_plan, &[bad_chunk]),
                Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("length mismatch")
            ));
        }

        // Out-of-bounds Copy span (past old_bytes.len()) and u64 arithmetic overflow.
        let oob_copy_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: 20,
                new_offset: 0,
                length: 10,
            }],
            total_size: 10,
            reused_bytes: 10,
            download_bytes: 0,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &oob_copy_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg))
                if msg.contains("exceeds local baseline length")
        ));

        let overflow_copy_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: u64::MAX - 2,
                new_offset: 0,
                length: 10,
            }],
            total_size: 10,
            reused_bytes: 10,
            download_bytes: 0,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &overflow_copy_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("overflows u64")
        ));

        // Non-contiguous Copy new_offset and Download offset (both gap and overlap).
        let copy_gap_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: 0,
                new_offset: 4,
                length: 4,
            }],
            total_size: 8,
            reused_bytes: 4,
            download_bytes: 0,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &copy_gap_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg))
                if msg.contains("copy operation 0") && msg.contains("does not match expected cursor")
        ));

        let download_gap_plan = DownloadPlan {
            operations: vec![
                PlanOperation::Copy {
                    old_offset: 0,
                    new_offset: 0,
                    length: 4,
                },
                PlanOperation::Download {
                    offset: 5,
                    length: 2,
                },
            ],
            total_size: 7,
            reused_bytes: 4,
            download_bytes: 2,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &download_gap_plan, &[b"XY".to_vec()]),
            Err(UpdaterError::DifferentialFailed(ref msg))
                if msg.contains("download operation 1")
                    && msg.contains("does not match expected cursor")
        ));

        // Mismatched plan.total_size: both cursor < total_size and cursor > total_size.
        let under_total_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: 0,
                new_offset: 0,
                length: 4,
            }],
            total_size: 8,
            reused_bytes: 4,
            download_bytes: 0,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &under_total_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("expected total_size")
        ));

        let over_total_plan = DownloadPlan {
            operations: vec![PlanOperation::Copy {
                old_offset: 0,
                new_offset: 0,
                length: 8,
            }],
            total_size: 4,
            reused_bytes: 8,
            download_bytes: 0,
        };
        assert!(matches!(
            reconstruct_artifact(&old_bytes, &over_total_plan, &[]),
            Err(UpdaterError::DifferentialFailed(ref msg)) if msg.contains("expected total_size")
        ));
    }
}
