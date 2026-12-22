#[cfg(feature = "python")]
use pyo3::prelude::*;
#[cfg(feature = "python")]
use pyo3::types::PyList;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

const MINHASH_PRIME: u64 = (1_u64 << 61) - 1;
const MAX_LSH_BUCKET_SIZE: usize = 80;

const COMPONENTS: [(&str, f64); 6] = [
    ("structure", 0.35),
    ("api", 0.20),
    ("fields", 0.15),
    ("calls", 0.15),
    ("control", 0.10),
    ("imports", 0.05),
];

#[derive(Clone, Debug)]
pub struct Profile {
    pub sets: [HashSet<String>; 6],
    pub lsh_features: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct Similarity {
    pub score: f64,
    pub containment: f64,
    pub shared_features: usize,
    pub components: Vec<(String, f64)>,
}

#[cfg(feature = "python")]
type PythonSimilarity = (f64, f64, usize, Vec<(String, f64)>);

#[cfg(feature = "python")]
fn set_attr(value: &Bound<'_, PyAny>, name: &str) -> PyResult<HashSet<String>> {
    value.getattr(name)?.extract()
}

#[cfg(feature = "python")]
fn profile_from(value: &Bound<'_, PyAny>) -> PyResult<Profile> {
    let structure = set_attr(value, "structure")?;
    let api = set_attr(value, "api")?;
    let fields = set_attr(value, "fields")?;
    let calls = set_attr(value, "calls")?;
    let control = set_attr(value, "control")?;
    let imports = set_attr(value, "imports")?;
    let mut lsh_features = structure.clone();
    lsh_features.extend(api.iter().cloned());
    lsh_features.extend(fields.iter().cloned());
    lsh_features.extend(calls.iter().cloned());
    lsh_features.extend(control.iter().cloned());
    Ok(Profile {
        sets: [structure, api, fields, calls, control, imports],
        lsh_features,
    })
}

#[cfg(feature = "python")]
fn profiles_from(values: &Bound<'_, PyList>) -> PyResult<Vec<Profile>> {
    values.iter().map(|value| profile_from(&value)).collect()
}

fn decimal_round(value: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (value * scale).round_ties_even() / scale
}

fn jaccard(left: &HashSet<String>, right: &HashSet<String>) -> Option<f64> {
    let shared = left.intersection(right).count();
    let union = left.len() + right.len() - shared;
    (union != 0).then(|| shared as f64 / union as f64)
}

fn jaccard_upper_bound(left: &HashSet<String>, right: &HashSet<String>) -> Option<f64> {
    if left.is_empty() && right.is_empty() {
        return None;
    }
    let larger = left.len().max(right.len());
    Some(left.len().min(right.len()) as f64 / larger as f64)
}

pub fn compare(left: &Profile, right: &Profile) -> Similarity {
    let mut components = Vec::with_capacity(COMPONENTS.len());
    let mut weighted_sum = 0.0;
    let mut weight_sum = 0.0;
    for (index, (name, weight)) in COMPONENTS.iter().enumerate() {
        let Some(value) = jaccard(&left.sets[index], &right.sets[index]) else {
            continue;
        };
        components.push(((*name).to_owned(), decimal_round(value, 4)));
        weighted_sum += weight * value;
        weight_sum += weight;
    }
    let intersection = left.lsh_features.intersection(&right.lsh_features).count();
    let denominator = left.lsh_features.len().min(right.lsh_features.len()).max(1);
    Similarity {
        score: decimal_round(
            if weight_sum == 0.0 {
                0.0
            } else {
                weighted_sum / weight_sum
            },
            4,
        ),
        containment: decimal_round(intersection as f64 / denominator as f64, 4),
        shared_features: intersection,
        components,
    }
}

pub fn safe_bound(left: &Profile, right: &Profile) -> Option<f64> {
    let mut weighted = 0.0;
    let mut weight_sum = 0.0;
    for (index, (_, weight)) in COMPONENTS.iter().enumerate() {
        let Some(upper) = jaccard_upper_bound(&left.sets[index], &right.sets[index]) else {
            continue;
        };
        weighted += weight * upper;
        weight_sum += weight;
    }
    (weight_sum != 0.0).then_some(weighted / weight_sum)
}

/// Conservatively bound the rounded score without intersecting the large structure set.
/// The other five feature sets are small enough to compare exactly during retrieval.
pub fn abstraction_upper_bound(left: &Profile, right: &Profile) -> Option<f64> {
    let mut weighted = 0.0;
    let mut weight_sum = 0.0;
    for (index, (_, weight)) in COMPONENTS.iter().enumerate() {
        let component = if index == 0 {
            jaccard_upper_bound(&left.sets[index], &right.sets[index])
        } else {
            jaccard(&left.sets[index], &right.sets[index])
        };
        if let Some(upper) = component {
            weighted += weight * upper;
            weight_sum += weight;
        }
    }
    // compare() rounds its aggregate score to four places. An unrounded bound
    // can fall below a threshold that the rounded exact score still reaches.
    (weight_sum != 0.0).then(|| decimal_round(weighted / weight_sum, 4))
}

pub fn exact_pairs(
    profiles: &[Profile],
    min_similarity: f64,
    min_shared_features: usize,
) -> (Vec<(usize, usize)>, usize) {
    let pair_universe = profiles
        .len()
        .saturating_mul(profiles.len().saturating_sub(1))
        / 2;
    let mut pairs = Vec::new();
    for left in 0..profiles.len() {
        for right in (left + 1)..profiles.len() {
            if profiles[left]
                .lsh_features
                .len()
                .min(profiles[right].lsh_features.len())
                < min_shared_features
            {
                continue;
            }
            // Rounded like compare()'s score, or a pair exactly at the threshold is lost.
            if safe_bound(&profiles[left], &profiles[right])
                .is_some_and(|bound| decimal_round(bound, 4) >= min_similarity)
            {
                pairs.push((left, right));
            }
        }
    }
    (pairs, pair_universe)
}

fn all_pairs(profile_count: usize) -> Vec<(usize, usize)> {
    let mut pairs =
        Vec::with_capacity(profile_count.saturating_mul(profile_count.saturating_sub(1)) / 2);
    for left in 0..profile_count {
        for right in (left + 1)..profile_count {
            pairs.push((left, right));
        }
    }
    pairs
}

pub fn minhash_signature(values: &[u64], permutations: usize) -> Vec<u64> {
    (0..permutations)
        .map(|index| {
            let multiplier =
                (0x9E37_79B1_85EB_CA87_u128 + 2 * index as u128) % MINHASH_PRIME as u128;
            let multiplier = if multiplier == 0 { 1 } else { multiplier };
            let offset = (0xC2B2_AE3D_27D4_EB4F_u128 * (index as u128 + 1)) % MINHASH_PRIME as u128;
            values
                .iter()
                .map(|&value| {
                    ((multiplier * value as u128 + offset) % MINHASH_PRIME as u128) as u64
                })
                .min()
                .unwrap_or(0)
        })
        .collect()
}

pub fn lsh_pairs(
    feature_hashes: Vec<Vec<u64>>,
    permutations: i64,
    band_size: i64,
) -> Result<Vec<(usize, usize)>, &'static str> {
    if permutations <= 0 {
        if permutations < 0
            && band_size < 0
            && (2..=MAX_LSH_BUCKET_SIZE).contains(&feature_hashes.len())
        {
            return Ok(all_pairs(feature_hashes.len()));
        }
        return Ok(Vec::new());
    }
    if feature_hashes.iter().any(Vec::is_empty) {
        return Err("min() arg is an empty sequence");
    }
    if band_size < 0 || feature_hashes.is_empty() {
        return Ok(Vec::new());
    }
    if band_size == 0 {
        return Err("band_size must not be zero");
    }

    let permutations = permutations as usize;
    let band_size = band_size as usize;
    let mut buckets: HashMap<(usize, Vec<u64>), Vec<usize>> = HashMap::new();
    for (profile_index, values) in feature_hashes.iter().enumerate() {
        let signature = minhash_signature(values, permutations);
        // The last band is short when band_size does not divide permutations.
        for (band, rows) in signature.chunks(band_size).enumerate() {
            buckets
                .entry((band, rows.to_vec()))
                .or_default()
                .push(profile_index);
        }
    }

    let mut pairs = BTreeSet::new();
    for members in buckets.values() {
        if members.len() < 2 || members.len() > MAX_LSH_BUCKET_SIZE {
            continue;
        }
        for left_position in 0..members.len() {
            for right_position in (left_position + 1)..members.len() {
                pairs.insert((members[left_position], members[right_position]));
            }
        }
    }
    Ok(pairs.into_iter().collect())
}

fn cached_similarity<'a>(
    profiles: &[Profile],
    cache: &'a mut HashMap<(usize, usize), Similarity>,
    left: usize,
    right: usize,
) -> &'a Similarity {
    let key = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    cache
        .entry(key)
        .or_insert_with(|| compare(&profiles[key.0], &profiles[key.1]))
}

pub type GroupResult = (Vec<usize>, Vec<(f64, f64, usize)>);

pub fn build_groups(
    profiles: &[Profile],
    pairs: Vec<(usize, usize)>,
    min_similarity: f64,
    min_shared_features: usize,
    max_family_size: usize,
) -> (Vec<GroupResult>, usize) {
    let mut cache = HashMap::new();
    let mut edges = Vec::new();
    for (left, right) in pairs {
        let similarity = cached_similarity(profiles, &mut cache, left, right);
        if similarity.score >= min_similarity && similarity.shared_features >= min_shared_features {
            edges.push((left, right, similarity.score, similarity.containment));
        }
    }
    edges.sort_by(|left, right| {
        right
            .2
            .partial_cmp(&left.2)
            .unwrap_or(Ordering::Equal)
            .then_with(|| right.3.partial_cmp(&left.3).unwrap_or(Ordering::Equal))
    });

    // Ordered members, so the early exit below compares the same pairs every run.
    let mut groups: Vec<Option<Vec<usize>>> =
        (0..profiles.len()).map(|index| Some(vec![index])).collect();
    let mut owner: Vec<usize> = (0..profiles.len()).collect();
    for (left, right, _, _) in edges {
        let left_owner = owner[left];
        let right_owner = owner[right];
        if left_owner == right_owner {
            continue;
        }
        let left_group = groups[left_owner].as_ref().expect("live left group");
        let right_group = groups[right_owner].as_ref().expect("live right group");
        if left_group.len() + right_group.len() > max_family_size {
            continue;
        }
        let cross_pairs: Vec<(usize, usize)> = left_group
            .iter()
            .flat_map(|&a| right_group.iter().map(move |&b| (a, b)))
            .collect();
        let mut complete_link = true;
        for (a, b) in cross_pairs {
            let similarity = cached_similarity(profiles, &mut cache, a, b);
            if similarity.score < min_similarity || similarity.shared_features < min_shared_features
            {
                complete_link = false;
                break;
            }
        }
        if !complete_link {
            continue;
        }
        let mut merged = groups[left_owner].take().expect("live left group");
        merged.extend(groups[right_owner].take().expect("live right group"));
        for &member in &merged {
            owner[member] = left_owner;
        }
        groups[left_owner] = Some(merged);
    }

    let mut results = Vec::new();
    for mut members in groups.into_iter().flatten() {
        if members.len() < 2 {
            continue;
        }
        members.sort_unstable();
        let mut similarities = Vec::new();
        for left_pos in 0..members.len() {
            for right_pos in (left_pos + 1)..members.len() {
                let similarity =
                    cached_similarity(profiles, &mut cache, members[left_pos], members[right_pos]);
                similarities.push((
                    similarity.score,
                    similarity.containment,
                    similarity.shared_features,
                ));
            }
        }
        results.push((members, similarities));
    }
    (results, cache.len())
}

#[cfg(feature = "python")]
#[pyfunction]
pub fn audit_file_family_compare(
    left: &Bound<'_, PyAny>,
    right: &Bound<'_, PyAny>,
) -> PyResult<PythonSimilarity> {
    let similarity = compare(&profile_from(left)?, &profile_from(right)?);
    Ok((
        similarity.score,
        similarity.containment,
        similarity.shared_features,
        similarity.components,
    ))
}

#[cfg(feature = "python")]
#[pyfunction]
pub fn audit_file_family_exact_pairs(
    py: Python<'_>,
    values: &Bound<'_, PyList>,
    min_similarity: f64,
    min_shared_features: usize,
) -> PyResult<(Vec<(usize, usize)>, usize)> {
    let profiles = profiles_from(values)?;
    Ok(py.detach(move || exact_pairs(&profiles, min_similarity, min_shared_features)))
}

#[cfg(feature = "python")]
#[pyfunction]
pub fn audit_file_family_lsh_pairs(
    py: Python<'_>,
    feature_hashes: Vec<Vec<u64>>,
    permutations: i64,
    band_size: i64,
) -> PyResult<Vec<(usize, usize)>> {
    py.detach(move || lsh_pairs(feature_hashes, permutations, band_size))
        .map_err(pyo3::exceptions::PyValueError::new_err)
}

#[cfg(feature = "python")]
#[pyfunction]
pub fn audit_file_family_groups(
    py: Python<'_>,
    values: &Bound<'_, PyList>,
    pairs: Vec<(usize, usize)>,
    min_similarity: f64,
    min_shared_features: usize,
    max_family_size: usize,
) -> PyResult<(Vec<GroupResult>, usize)> {
    let profiles = profiles_from(values)?;
    Ok(py.detach(move || {
        build_groups(
            &profiles,
            pairs,
            min_similarity,
            min_shared_features,
            max_family_size,
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(sets: [HashSet<String>; 6]) -> Profile {
        let lsh_features = sets[..5].iter().flatten().cloned().collect();
        Profile { sets, lsh_features }
    }

    #[test]
    fn abstraction_bound_preserves_rounded_acceptance_at_threshold() {
        let left = profile(std::array::from_fn(|index| {
            (0..if index == 0 { 3999 } else { 0 })
                .map(|slot| slot.to_string())
                .collect()
        }));
        let right = profile(std::array::from_fn(|index| {
            (0..if index == 0 { 4999 } else { 0 })
                .map(|slot| slot.to_string())
                .collect()
        }));
        assert!(safe_bound(&left, &right).unwrap() < 0.8);
        assert_eq!(compare(&left, &right).score, 0.8);
        assert_eq!(abstraction_upper_bound(&left, &right), Some(0.8));
    }

    #[test]
    fn abstraction_bound_is_safe_and_tighter_for_varied_component_sets() {
        let mut tighter = false;
        for seed in 0..128 {
            let left = profile(std::array::from_fn(|component| {
                (0..(seed + component * 7) % 41)
                    .map(|slot| format!("{component}:{}", slot % 29))
                    .collect()
            }));
            let right = profile(std::array::from_fn(|component| {
                (0..(seed * 3 + component * 11) % 43)
                    .map(|slot| format!("{component}:{}", (slot + seed % 13) % 31))
                    .collect()
            }));
            let exact = compare(&left, &right).score;
            let upper = abstraction_upper_bound(&left, &right).unwrap_or(0.0);
            let cardinal = decimal_round(safe_bound(&left, &right).unwrap_or(0.0), 4);
            assert!(upper >= exact, "seed {seed}: bound {upper} < exact {exact}");
            assert!(upper <= cardinal);
            for threshold in [0.0, 0.55, 0.70, 0.80, 0.90, 1.0] {
                assert!(exact < threshold || upper >= threshold);
            }
            tighter |= upper < cardinal;
        }
        assert!(tighter);
        let empty = profile(std::array::from_fn(|_| HashSet::new()));
        assert_eq!(abstraction_upper_bound(&empty, &empty), None);
    }

    /// Only the structure set is filled, so the score is that set's Jaccard index.
    fn structure(range: std::ops::RangeInclusive<usize>) -> Profile {
        let mut sets = std::array::from_fn(|_| HashSet::new());
        sets[0] = range.map(|slot| slot.to_string()).collect();
        profile(sets)
    }

    #[test]
    fn compare_weighs_components_and_reports_containment() {
        let mut left = std::array::from_fn(|_| HashSet::new());
        let mut right = left.clone();
        left[0] = ["a", "b", "c"].map(String::from).into();
        right[0] = ["b", "c", "d", "e"].map(String::from).into();
        left[1] = ["f"].map(String::from).into();
        right[1] = ["f"].map(String::from).into();
        let found = compare(&profile(left), &profile(right));
        // structure 2/5 at weight .35, api 1/1 at weight .20
        assert_eq!(found.score, 0.6182);
        assert_eq!(found.containment, 0.75);
        assert_eq!(found.shared_features, 3);
        assert_eq!(
            found.components,
            vec![("structure".into(), 0.4), ("api".into(), 1.0)]
        );
        let empty = structure(std::ops::RangeInclusive::new(1, 0));
        let nothing = compare(&empty, &empty);
        assert_eq!((nothing.score, nothing.containment), (0.0, 0.0));
    }

    #[test]
    fn exact_pairs_keeps_only_pairs_that_could_reach_the_threshold() {
        let profiles = [structure(1..=10), structure(1..=8), structure(1..=4)];
        assert_eq!(exact_pairs(&profiles, 0.8, 1), (vec![(0, 1)], 3));
        assert_eq!(exact_pairs(&profiles, 0.5, 4).0, vec![(0, 1), (1, 2)]);
        assert_eq!(exact_pairs(&profiles, 0.5, 5).0, vec![(0, 1)]);
    }

    #[test]
    fn minhash_matches_an_independent_calculation() {
        assert_eq!(
            minhash_signature(&[3, 1 << 40, u64::MAX], 3),
            vec![1044054661681805188, 3317840248387156, 197727151863243183]
        );
    }

    #[test]
    fn lsh_pairs_joins_equal_features_and_drops_crowded_buckets() {
        let pairs = |hashes, bands| lsh_pairs(hashes, 8, bands).unwrap();
        assert_eq!(
            pairs(vec![vec![1, 2], vec![900, 901], vec![1, 2]], 2),
            vec![(0, 2)]
        );
        // Sharing one of two features agrees on some bands but not on all eight rows.
        assert_eq!(pairs(vec![vec![1, 2], vec![1, 3]], 1), vec![(0, 1)]);
        assert!(pairs(vec![vec![1, 2], vec![1, 3]], 8).is_empty());
        assert_eq!(pairs(vec![vec![7]; 80], 2).len(), 80 * 79 / 2);
        assert!(pairs(vec![vec![7]; 81], 2).is_empty());
    }

    #[test]
    fn lsh_pairs_handles_every_parameter_sign() {
        let two = || vec![vec![1], vec![2]];
        assert_eq!(lsh_pairs(two(), -1, -1), Ok(vec![(0, 1)]));
        assert_eq!(
            lsh_pairs(vec![vec![1], vec![2], vec![3]], -1, -1),
            Ok(vec![(0, 1), (0, 2), (1, 2)])
        );
        assert_eq!(lsh_pairs(vec![vec![1]; 81], -1, -1), Ok(vec![]));
        assert_eq!(lsh_pairs(two(), -1, 1), Ok(vec![]));
        assert_eq!(lsh_pairs(two(), 0, -1), Ok(vec![]));
        assert_eq!(lsh_pairs(two(), 4, -1), Ok(vec![]));
        assert!(lsh_pairs(vec![vec![1], vec![]], 4, 2).is_err());
    }

    #[test]
    fn lsh_pairs_accepts_a_band_size_that_does_not_divide_the_permutations() {
        assert_eq!(lsh_pairs(vec![vec![1], vec![1]], 5, 2), Ok(vec![(0, 1)]));
    }

    #[test]
    fn lsh_pairs_reports_a_zero_band_size() {
        assert!(lsh_pairs(vec![vec![1], vec![1]], 4, 0).is_err());
    }

    #[test]
    fn a_family_needs_every_pair_to_match_not_just_a_chain() {
        // 0~1 and 1~2 score .8333; 0~2 scores .6667.
        let profiles = [structure(1..=10), structure(1..=12), structure(3..=12)];
        let chain = vec![(0, 1), (1, 2)];
        let (strict, compared) = build_groups(&profiles, chain.clone(), 0.8, 1, 9);
        assert_eq!(strict, vec![(vec![0, 1], vec![(0.8333, 1.0, 10)])]);
        assert_eq!(compared, 3);
        let (loose, _) = build_groups(&profiles, chain.clone(), 0.6, 1, 9);
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].0, vec![0, 1, 2]);
        assert_eq!(loose[0].1.len(), 3);
        // The size limit, the score and the shared-feature floor are all inclusive.
        assert_eq!(build_groups(&profiles, chain.clone(), 0.6, 1, 3).0, loose);
        assert_eq!(
            build_groups(&profiles, chain.clone(), 0.6, 1, 2).0[0].0,
            vec![0, 1]
        );
        assert_eq!(
            build_groups(&profiles, chain.clone(), 0.8333, 10, 9).0,
            strict
        );
        assert!(build_groups(&profiles, chain.clone(), 0.8334, 1, 9)
            .0
            .is_empty());
        assert!(build_groups(&profiles, chain, 0.8, 11, 9).0.is_empty());
    }

    #[test]
    fn the_best_match_is_joined_first() {
        // 1~2 (.9167) must win over 0~1 (.8333) although it is listed second.
        let profiles = [structure(1..=10), structure(1..=12), structure(2..=12)];
        let (groups, _) = build_groups(&profiles, vec![(0, 1), (1, 2)], 0.8, 1, 9);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, vec![1, 2]);
    }

    #[test]
    fn the_comparison_count_is_the_same_on_every_run() {
        let profiles = [
            structure(1..=10),
            structure(1..=12),
            structure(3..=12),
            structure(2..=12),
        ];
        let counts: BTreeSet<usize> = (0..64)
            .map(|_| build_groups(&profiles, vec![(0, 1), (2, 3), (1, 2)], 0.8, 1, 9).1)
            .collect();
        assert_eq!(counts.len(), 1, "counts varied between runs: {counts:?}");
    }
}
