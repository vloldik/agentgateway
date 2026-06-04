//! Comparison benchmarks for the PII phone-number recognizer migration.
//!
//! These benchmarks contrast the new `rlibphonenumber` streaming matcher
//! (which powers `PhoneRecognizer` after the migration) against the previous
//! approach built on the `phonenumber` crate (a candidate regex + a manual loop
//! over a fixed region list, gated by `is_valid`).
//!
//! Run with:
//! ```text
//! cargo bench -F internal_benches --bench phone_bench
//! ```
use divan::Bencher;
use rlibphonenumber::Region;
use rlibphonenumber::phonenumber_matcher::FindNumberExt;

#[allow(unused)]
use agentgateway as _;

/// The seven regions the legacy recognizer was hard-coded to probe.
const LEGACY_REGIONS: &[Region] = &[
	Region::US,
	Region::GB,
	Region::DE,
	Region::IL,
	Region::IN,
	Region::CA,
	Region::BR,
];

/// A realistic chunk of free text containing phone numbers from many countries
/// (some inside the legacy region list, several outside it) mixed with noise.
const SAMPLE: &str = "\
Hi team, please reach the US desk at (650) 253-0000 or +1-650-253-0001. \
The London office is on 020 7183 8750 and the Berlin one on +49 30 901820. \
For APAC, call Tokyo +81 3-3224-9999 or Sydney +61 2 9374 4000. \
Our Paris line is 01 70 18 99 00 and the São Paulo branch is +55 11 2575 8888. \
Unrelated ids: order 1234567, invoice 2024-00917, ratio 16:9, not a phone 42. \
Indian support: +91 22 2778 9999, Israeli sales: +972 3-376-5000.";

fn main() {
	#[cfg(all(not(test), not(feature = "internal_benches")))]
	panic!("benches must have -F internal_benches");
	divan::main();
}

/// New default behaviour: detect numbers from *every* supported region.
#[divan::bench]
fn rlibphonenumber_auto_region(b: Bencher) {
	b.bench(|| divan::black_box(SAMPLE.find_phone_numbers_auto_region().count()));
}

/// New behaviour restricted to the same 7 regions the legacy code supported.
#[divan::bench]
fn rlibphonenumber_fixed_regions(b: Bencher) {
	b.bench(|| {
		divan::black_box(
			SAMPLE
				.find_phone_numbers_with_regions(LEGACY_REGIONS.iter().copied())
				.count(),
		)
	});
}

/// The previous `phonenumber`-crate implementation, reconstructed verbatim.
#[divan::bench]
fn legacy_phonenumber_loop(b: Bencher) {
	b.bench(|| divan::black_box(legacy_phonenumber_count(SAMPLE)));
}

fn legacy_phonenumber_count(text: &str) -> usize {
	use std::sync::LazyLock;

	use phonenumber::{country, parse};
	use regex::Regex;

	static CANDIDATE_RE: LazyLock<Regex> =
		LazyLock::new(|| Regex::new(r"(?i)(^|[^0-9])([+()]?[0-9][0-9\s().\-]{6,30})").unwrap());

	fn to_country(code: &str) -> Option<country::Id> {
		match code {
			"US" => Some(country::US),
			"CA" => Some(country::CA),
			"GB" => Some(country::GB),
			"DE" => Some(country::DE),
			"IL" => Some(country::IL),
			"IN" => Some(country::IN),
			"BR" => Some(country::BR),
			_ => None,
		}
	}

	const LEGACY_REGION_CODES: &[&str] = &["US", "GB", "DE", "IL", "IN", "CA", "BR"];

	let mut count = 0usize;
	for caps in CANDIDATE_RE.captures_iter(text) {
		let candidate = caps.get(2).unwrap().as_str();
		for &region in LEGACY_REGION_CODES {
			let Some(country) = to_country(region) else {
				continue;
			};
			if let Ok(num) = parse(Some(country), candidate) {
				if num.is_valid() {
					count += 1;
					break;
				}
			}
		}
	}
	count
}

/// Single-number parsing micro-benchmark: `rlibphonenumber` vs `phonenumber`.
#[divan::bench(name = "parse_single/rlibphonenumber")]
fn parse_single_rlib(b: Bencher) {
	b.bench(|| {
		let parsed = rlibphonenumber::PhoneNumber::parse(
			divan::black_box("+1 650-253-0000"),
			Some(Region::US),
		);
		divan::black_box(parsed.is_ok())
	});
}

#[divan::bench(name = "parse_single/phonenumber")]
fn parse_single_phonenumber(b: Bencher) {
	b.bench(|| {
		let parsed = phonenumber::parse(
			Some(phonenumber::country::US),
			divan::black_box("+1 650-253-0000"),
		);
		divan::black_box(parsed.is_ok())
	});
}
