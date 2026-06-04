use crate::llm::policy::pii::email_recognizer::EmailRecognizer;
use crate::llm::policy::pii::phone_recognizer::PhoneRecognizer;
use crate::llm::policy::pii::recognizer::Recognizer;
use crate::llm::policy::pii::url_recognizer::UrlRecognizer;
use crate::llm::policy::pii::{recognizer_result, *};

/// The set of regions the legacy `phonenumber`-based recognizer was hard-coded
/// to probe. Kept here so the comparison tests below mirror the old behaviour
/// exactly.
const LEGACY_REGIONS: &[&str] = &["US", "GB", "DE", "IL", "IN", "CA", "BR"];

/// A faithful reimplementation of the *previous* `phonenumber`-crate based
/// recognizer (candidate regex + manual loop over a fixed region list + an
/// `is_valid` gate). It exists only so the tests can prove that the new
/// `rlibphonenumber` matcher is at least as capable as the code it replaces.
fn legacy_phonenumber_recognize(text: &str) -> Vec<String> {
	use once_cell::sync::Lazy;
	use phonenumber::{country, parse};
	use regex::Regex;

	static CANDIDATE_RE: Lazy<Regex> =
		Lazy::new(|| Regex::new(r"(?i)(^|[^0-9])([+()]?[0-9][0-9\s().\-]{6,30})").unwrap());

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

	let mut out = Vec::new();
	for caps in CANDIDATE_RE.captures_iter(text) {
		let m = caps.get(2).unwrap();
		let candidate = m.as_str();
		for &region in LEGACY_REGIONS {
			let Some(country) = to_country(region) else {
				continue;
			};
			if let Ok(num) = parse(Some(country), candidate) {
				if num.is_valid() {
					out.push(digits_only(candidate));
					break;
				}
			}
		}
	}
	out.sort();
	out.dedup();
	out
}

fn digits_only(s: &str) -> String {
	s.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn normalized_matches(results: &[recognizer_result::RecognizerResult]) -> Vec<String> {
	let mut v: Vec<String> = results.iter().map(|r| digits_only(&r.matched)).collect();
	v.sort();
	v.dedup();
	v
}

/// On the regions the legacy recognizer supported, the new `rlibphonenumber`
/// matcher (restricted to the same region subset and the same strictness) must
/// find a *superset* of what the old `phonenumber` loop found: migrating must
/// never regress recall on the previously supported countries.
#[test]
fn test_phone_parity_with_legacy_on_shared_regions() {
	use rlibphonenumber::Region;
	use rlibphonenumber::phonenumber_matcher::Leniency;

	let text = "US office (650) 253-0000, UK line 020 7183 8750, DE +49 30 901820, \
		and reach support at +1-650-253-0001.";

	let legacy = legacy_phonenumber_recognize(text);

	let recognizer = PhoneRecognizer::new()
		.with_regions([Region::US, Region::GB, Region::DE, Region::IL, Region::IN, Region::CA, Region::BR])
		.with_leniency(Leniency::Valid);
	let new = normalized_matches(&recognizer.recognize(text));

	for found in &legacy {
		assert!(
			new.contains(found),
			"rlibphonenumber missed a number the legacy phonenumber loop found: {found}\n\
			 legacy={legacy:?}\n new={new:?}"
		);
	}
}

/// The whole point of the migration: the legacy recognizer could only detect
/// national-format numbers from its 7 hard-coded countries, while the new
/// auto-region matcher detects numbers from *any* supported region. Here a
/// French national-format number is invisible to the legacy loop but found by
/// the new recognizer.
#[test]
fn test_phone_detects_regions_legacy_misses() {
	use rlibphonenumber::phonenumber_matcher::Leniency;

	// French number written in national format (no +33). FR is not in the
	// legacy region list, so the old loop cannot validate it.
	let text = "Notre bureau de Paris : 01 70 18 99 00.";

	let legacy = legacy_phonenumber_recognize(text);
	assert!(
		legacy.is_empty(),
		"legacy loop unexpectedly matched a non-listed-region number: {legacy:?}"
	);

	let recognizer = PhoneRecognizer::new().with_leniency(Leniency::Valid);
	let new = normalized_matches(&recognizer.recognize(text));
	assert!(
		new.contains(&"0170189900".to_string()),
		"auto-region matcher should detect the French national number, got {new:?}"
	);
}

/// International-format numbers (with a `+` country code) are detected
/// regardless of the configured default regions, including countries far
/// outside the legacy list.
#[test]
fn test_phone_detects_international_numbers_any_country() {
	let text = "JP: +81 3-3224-9999, AU: +61 2 9374 4000, BR: +55 11 2575 8888.";
	let recognizer = PhoneRecognizer::new();
	let results = recognizer.recognize(text);

	// Three distinct international numbers from three different countries.
	let matches = normalized_matches(&results);
	assert!(
		matches.len() >= 3,
		"expected at least 3 international numbers, got {matches:?}"
	);
}

#[test]
fn test_recognize() {
	let text = "Contact us at support@example.com, call (123) 456-7890, or visit https://example.com for more info. Or try info@domain.org, +1-800-555-1234, and http://another-site.org.";

	// Create recognizers
	let url_recognizer = UrlRecognizer::new();
	let email_recognizer = EmailRecognizer::new();
	let phone_recognizer = PhoneRecognizer::new();

	// Use trait objects for polymorphism
	let recognizers: Vec<&dyn Recognizer> =
		vec![&url_recognizer, &email_recognizer, &phone_recognizer];

	for recognizer in recognizers {
		let results = recognizer.recognize(text);
		println!("Results for {}:", recognizer.name());
		for result in results {
			println!(
				"  [{}-{}] {} (score: {})",
				result.start, result.end, result.matched, result.score
			);
		}
	}
}

#[test]
fn test_email_recognizer() {
	let recognizer = EmailRecognizer::new();

	// Test valid email addresses
	let text = "Contact us at test@example.com or support@domain.org";
	let results = recognizer.recognize(text);

	assert_eq!(results.len(), 2);
	assert_eq!(results[0].matched, "test@example.com");
	assert_eq!(results[1].matched, "support@domain.org");
	assert!(results[0].score > 0.0);
	assert!(results[1].score > 0.0);
}

#[test]
fn test_phone_recognizer() {
	let recognizer = PhoneRecognizer::new();

	// Test various phone number formats
	let text = "Call us at (123) 456-7890 or +1-800-555-1234 or 555.123.4567";
	let results = recognizer.recognize(text);

	assert!(results.len() >= 3);
	// Check that we found phone numbers
	let matched_numbers: Vec<&str> = results.iter().map(|r| r.matched.as_str()).collect();
	assert!(
		matched_numbers
			.iter()
			.any(|&s| s.contains("(123) 456-7890"))
	);
	assert!(
		matched_numbers
			.iter()
			.any(|&s| s.contains("+1-800-555-1234"))
	);
}

#[test]
fn test_url_recognizer() {
	let recognizer = UrlRecognizer::new();

	// Test various URL formats
	let text = "Visit https://example.com or http://another-site.org or www.test.com";
	let results = recognizer.recognize(text);

	assert!(results.len() >= 2);
	// Check that we found URLs
	let matched_urls: Vec<&str> = results.iter().map(|r| r.matched.as_str()).collect();
	assert!(
		matched_urls
			.iter()
			.any(|&s| s.contains("https://example.com"))
	);
	assert!(
		matched_urls
			.iter()
			.any(|&s| s.contains("http://another-site.org"))
	);
}

#[test]
fn test_credit_card_recognizer() {
	let recognizer = credit_card_recognizer::CreditCardRecognizer::new();

	// Test credit card numbers (using test numbers)
	let text = "Card number: 4111-1111-1111-1111 or 5555-5555-5555-4444";
	let results = recognizer.recognize(text);

	// Should find credit card patterns
	assert!(!results.is_empty());
	for result in results {
		assert!(result.score > 0.0);
		assert!(result.matched.contains("1111") || result.matched.contains("5555"));
	}
}

#[test]
fn test_ssn_recognizer() {
	let recognizer = us_ssn_recognizer::UsSsnRecognizer::new();

	// Test SSN patterns (using test numbers)
	let text = "SSN: 123-45-6789 or 987-65-4321";
	let results = recognizer.recognize(text);

	// Should find SSN patterns
	assert!(!results.is_empty());
	for result in results {
		assert!(result.score > 0.0);
		assert!(result.matched.contains("-"));
	}
}

#[test]
fn test_ca_sin_recognizer() {
	let recognizer = ca_sin_recognizer::CaSinRecognizer::new();

	// Test formatted SINs with hyphens (using test numbers)
	let text = "SIN: 123-456-789 or 987-654-321";
	let results = recognizer.recognize(text);

	// Should find formatted SIN patterns
	assert!(!results.is_empty());
	for result in results {
		assert!(result.score > 0.0);
		assert!(result.matched.contains("-"));
		// Verify it's 9 digits with hyphens
		let digits_only: String = result
			.matched
			.chars()
			.filter(|c| c.is_ascii_digit())
			.collect();
		assert_eq!(digits_only.len(), 9);
	}
}

#[test]
fn test_ca_sin_recognizer_formatted_with_spaces() {
	let recognizer = ca_sin_recognizer::CaSinRecognizer::new();

	// Test formatted SINs with spaces
	let text = "SIN: 123 456 789 or 987 654 321";
	let results = recognizer.recognize(text);

	// Should find formatted SIN patterns
	assert!(!results.is_empty());
	for result in results {
		assert!(result.score > 0.0);
		// Verify it's 9 digits
		let digits_only: String = result
			.matched
			.chars()
			.filter(|c| c.is_ascii_digit())
			.collect();
		assert_eq!(digits_only.len(), 9);
	}
}

#[test]
fn test_ca_sin_recognizer_unformatted() {
	let recognizer = ca_sin_recognizer::CaSinRecognizer::new();

	// Test unformatted SINs (using test numbers)
	let text = "SIN: 123456789 or 987654321";
	let results = recognizer.recognize(text);

	// Should find unformatted SIN patterns (lower confidence)
	assert!(!results.is_empty());
	for result in results {
		assert!(result.score > 0.0);
		// Verify it's exactly 9 digits
		assert_eq!(result.matched.len(), 9);
		assert!(result.matched.chars().all(|c| c.is_ascii_digit()));
	}
}

#[test]
fn test_ca_sin_recognizer_mixed_formats() {
	let recognizer = ca_sin_recognizer::CaSinRecognizer::new();

	// Test mixed formats
	let text = "SINs: 123-456-789, 987 654 321, and 456789012";
	let results = recognizer.recognize(text);

	// Should find all three formats
	assert!(results.len() >= 3);

	let matched_texts: Vec<&str> = results.iter().map(|r| r.matched.as_str()).collect();

	// Check for formatted with hyphens
	assert!(matched_texts.contains(&"123-456-789"));
	// Check for formatted with spaces
	assert!(matched_texts.contains(&"987 654 321"));
	// Check for unformatted
	assert!(matched_texts.contains(&"456789012"));

	// Verify scores: formatted should have higher confidence
	for result in results {
		if result.matched.contains("-") || result.matched.contains(" ") {
			assert!(
				result.score >= 0.7,
				"Formatted SIN should have score >= 0.7, got {}",
				result.score
			);
		} else {
			assert!(
				result.score >= 0.3,
				"Unformatted SIN should have score >= 0.3, got {}",
				result.score
			);
		}
	}
}

#[test]
fn test_pattern_recognizer() {
	let mut recognizer = pattern_recognizer::PatternRecognizer::new("TEST", vec!["test".to_string()]);
	recognizer.add_pattern("test", r"\btest\b", 1.0);
	let results = recognizer.recognize("this is a test string");
	assert_eq!(
		results,
		vec![recognizer_result::RecognizerResult {
			entity_type: "TEST".to_string(),
			matched: "test".to_string(),
			start: 10,
			end: 14,
			score: 1.0,
		}]
	);
}

#[test]
fn test_multiple_recognizers() {
	let text = "User: john.doe@example.com, Phone: (555) 123-4567, Website: https://example.com, Card: 4111-1111-1111-1111, SSN: 123-45-6789";

	let email_recognizer = EmailRecognizer::new();
	let phone_recognizer = PhoneRecognizer::new();
	let url_recognizer = UrlRecognizer::new();
	let cc_recognizer = credit_card_recognizer::CreditCardRecognizer::new();
	let ssn_recognizer = us_ssn_recognizer::UsSsnRecognizer::new();

	let recognizers: Vec<&dyn Recognizer> = vec![
		&email_recognizer,
		&phone_recognizer,
		&url_recognizer,
		&cc_recognizer,
		&ssn_recognizer,
	];

	let mut total_results = 0;
	for recognizer in recognizers {
		let results = recognizer.recognize(text);
		total_results += results.len();

		// Each recognizer should find at least one match
		assert!(
			!results.is_empty(),
			"{} found no matches",
			recognizer.name()
		);

		for result in results {
			assert!(
				result.score > 0.0,
				"Score should be positive for {}",
				recognizer.name()
			);
			assert!(
				!result.matched.is_empty(),
				"Match should not be empty for {}",
				recognizer.name()
			);
		}
	}

	// Should find multiple types of PII
	assert!(
		total_results >= 5,
		"Expected at least 5 total matches, got {total_results}"
	);
}
