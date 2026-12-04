use leptos::prelude::*;

#[derive(Clone, Debug)]
pub struct CounterOptions {
    pub decimals: u8,
    pub minimum_integer_digits: u8,
    /// Group digits with this character, for example `Some(',')`.
    pub grouping: Option<char>,
    pub decimal_separator: char,
    pub prefix: String,
    pub suffix: String,
    pub entry_ms: u32,
    pub digit_ms: u32,
    /// Announce target value changes to assistive technology.
    pub announce: bool,
}

impl Default for CounterOptions {
    fn default() -> Self {
        Self {
            decimals: 0,
            minimum_integer_digits: 1,
            grouping: None,
            decimal_separator: '.',
            prefix: String::new(),
            suffix: String::new(),
            entry_ms: 650,
            digit_ms: 180,
            announce: false,
        }
    }
}

impl CounterOptions {
    fn number(&self, value: f64) -> String {
        if !value.is_finite() {
            return "—".into();
        }
        let precision = self.decimals.min(10) as usize;
        let formatted = format!("{:.*}", precision, value.abs());
        let (integer, fraction) = formatted.split_once('.').unwrap_or((&formatted, ""));
        let width = integer
            .len()
            .max(self.minimum_integer_digits.min(32) as usize);
        let integer = format!("{integer:0>width$}");
        let mut result = String::new();
        if value.is_sign_negative() && formatted.bytes().any(|byte| matches!(byte, b'1'..=b'9')) {
            result.push('−');
        }
        for (index, digit) in integer.chars().enumerate() {
            if index != 0 && (integer.len() - index).is_multiple_of(3) {
                result.extend(self.grouping);
            }
            result.push(digit);
        }
        if !fraction.is_empty() {
            result.push(self.decimal_separator);
            result.push_str(fraction);
        }
        result
    }
}

/// A number with independent digit transitions. The server renders the final target value.
#[component]
pub fn Counter(
    #[prop(into)] value: Signal<f64>,
    #[prop(optional)] options: CounterOptions,
    #[prop(optional, into)] class: String,
) -> impl IntoView {
    let number = Memo::new({
        let options = options.clone();
        move |_| options.number(value.get())
    });
    let label = {
        let prefix = options.prefix.clone();
        let suffix = options.suffix.clone();
        move || format!("{prefix}{}{suffix}", number.get())
    };
    let zero = options.number(0.0);
    view! {
        <span class=format!("ak-counter {class}") data-ak-counter=""
            data-number=move || number.get()
            data-zero=zero
            data-value=move || value.get().to_string()
            data-decimals=options.decimals.min(10)
            data-min-digits=options.minimum_integer_digits.min(32)
            data-decimal=options.decimal_separator.to_string()
            data-grouping=options.grouping.map(|separator| separator.to_string())
            data-entry-ms=options.entry_ms data-digit-ms=options.digit_ms>
            <span class="ak-visually-hidden" aria-live=options.announce.then_some("polite")
                aria-atomic=options.announce.then_some("true")>{label}</span>
            <span aria-hidden="true" class="ak-counter-visible">
                <span>{options.prefix}</span>
                <span data-ak-counter-static="">{move || number.get()}</span>
                <span data-ak-counter-digits="" data-ak-owned=""></span>
                <span>{options.suffix}</span>
            </span>
        </span>
    }
}
