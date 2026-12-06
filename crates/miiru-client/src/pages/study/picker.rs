use aikyatchi::{
    Button, ButtonSize, ButtonVariant, PickerItem, SegmentedPicker, Table, TableBorders,
    TableDensity, TableHeader, TableOptions,
};
use leptos::prelude::*;
use miiru_shared::kana::{Mode, Preferences, SOUNDS, SavedTrainer, Script, Set as SoundSet, Sound};

#[component]
pub(super) fn CharacterPicker(
    saved: RwSignal<SavedTrainer>,
    prefs: Memo<Preferences>,
    change: Callback<Preferences>,
) -> impl IntoView {
    let set = RwSignal::new(SoundSet::Gojuon);
    let toggle = move |keys: &[&str]| {
        let mut p = prefs.get_untracked();
        if keys.iter().all(|key| p.selected.contains(*key)) {
            p.selected.retain(|key| !keys.contains(&key.as_str()));
        } else {
            p.selected.extend(keys.iter().map(|key| (*key).to_owned()));
        }
        if !p.selected.is_empty() {
            change.run(p);
        }
    };
    let set_name = move || match set.get() {
        SoundSet::Gojuon => "gojuon",
        SoundSet::Voiced => "voiced",
        SoundSet::Yoon => "yoon",
    };
    view! {
        <div class="ak-stack">
            <div class="ak-cluster kana-picker-tools">
                <SegmentedPicker name="kana-character-set" label="Character set" size=ButtonSize::Small
                    items=vec![PickerItem::new("gojuon", "Gojuon"), PickerItem::new("voiced", "Dakuten"), PickerItem::new("yoon", "Yoon")]
                    selected=Signal::derive(move || set_name().to_owned())
                    on_change=Callback::new(move |value: String| set.set(match value.as_str() { "voiced" => SoundSet::Voiced, "yoon" => SoundSet::Yoon, _ => SoundSet::Gojuon })) />
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| {
                    let mut p = prefs.get_untracked();
                    p.selected = Preferences::default().selected;
                    change.run(p);
                })>"Core only"</Button>
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet" on_press=Callback::new(move |_| {
                    let mut p = prefs.get_untracked();
                    p.selected = SOUNDS.iter().map(|s| s.romaji.into()).collect();
                    change.run(p);
                })>"Select all"</Button>
                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet"
                    pressed=Signal::derive(move || prefs.with(|p| SOUNDS.iter().filter(|s| s.set == set.get()).all(|s| p.selected.contains(s.romaji))))
                    on_press=Callback::new(move |_| {
                        let keys: Vec<_> = SOUNDS.iter().filter(|s| s.set == set.get_untracked()).map(|s| s.romaji).collect();
                        toggle(&keys);
                    })>"Toggle set"</Button>
            </div>
            <Show when=move || prefs.with(|p| p.mode == Mode::Words)>
                <p class="kana-muted">"Word practice uses its own deck."</p>
            </Show>
            {move || {
                let current = set.get();
                let mut groups: Vec<Vec<&Sound>> = Vec::new();
                for sound in SOUNDS.iter().filter(|sound| sound.set == current) {
                    if let Some(group) = groups.last_mut().filter(|group| group[0].group == sound.group) {
                        group.push(sound);
                    } else {
                        groups.push(vec![sound]);
                    }
                }
                let rows: &[(&str, u8)] = match current {
                    SoundSet::Gojuon => &[("a", b'a'), ("i", b'i'), ("u", b'u'), ("e", b'e'), ("o", b'o'), ("n", b'n')],
                    SoundSet::Voiced => &[("a", b'a'), ("i", b'i'), ("u", b'u'), ("e", b'e'), ("o", b'o')],
                    SoundSet::Yoon => &[("ya", b'a'), ("yu", b'u'), ("yo", b'o')],
                };
                let options = TableOptions {
                    header: TableHeader::Plain,
                    density: TableDensity::Compact,
                    borders: TableBorders::None,
                    hover_rows: false,
                    framed: false,
                    min_width: (groups.len() >= 10).then(|| "21.5rem".into()),
                    ..TableOptions::default()
                };
                let header_groups = StoredValue::new(groups.clone());
                let head = move || {
                    let headers = header_groups.with_value(|groups| groups.iter().map(|sounds| {
                        let group = sounds[0].romaji;
                        let keys = StoredValue::new(sounds.iter().map(|sound| sound.romaji).collect::<Vec<_>>());
                        view! {
                            <th scope="col">
                                <Button size=ButtonSize::Small variant=ButtonVariant::Ghost class="kana-quiet kana-column"
                                    accessible_label=format!("Toggle {group} group")
                                    pressed=Signal::derive(move || prefs.with(|p| keys.with_value(|keys| keys.iter().all(|key| p.selected.contains(*key)))))
                                    on_press=Callback::new(move |_| keys.with_value(|keys| toggle(keys)))>{group}</Button>
                            </th>
                        }
                    }).collect_view());
                    view! { <tr><td></td>{headers}</tr> }
                };
                let body = rows.iter().map(|&(label, vowel)| {
                    let cells = groups.iter().map(|group| {
                        let sound = group.iter().copied().find(|sound| sound.romaji.as_bytes().last() == Some(&vowel));
                        view! {
                            <td>{sound.map(|sound| view! {
                                <SoundCell sound=sound saved=saved prefs=prefs
                                    toggle=Callback::new(move |key| toggle(&[key])) />
                            })}</td>
                        }
                    }).collect_view();
                    view! { <tr><th scope="row">{label}</th>{cells}</tr> }
                }).collect_view();
                view! {
                    <Table class="kana-matrix-scroll" label="Selectable kana by sound" options=options head=head>
                        {body}
                    </Table>
                }
            }}
        </div>
    }
}

#[component]
fn SoundCell(
    sound: &'static Sound,
    saved: RwSignal<SavedTrainer>,
    prefs: Memo<Preferences>,
    toggle: Callback<&'static str>,
) -> impl IntoView {
    let mastery = Memo::new(move |_| {
        let script = prefs.with(|p| p.script);
        saved.with(|s| {
            let values = [
                (Script::Hiragana, sound.hiragana),
                (Script::Katakana, sound.katakana),
            ];
            let mut attempts = 0_u128;
            let mut correct = 0_u128;
            for (kind, kana) in values {
                if (kind == script || script == Script::Both)
                    && let Some(stat) = s.trainer.stats.get(kana)
                {
                    attempts += u128::from(stat.attempts);
                    correct += u128::from(stat.correct);
                }
            }
            if attempts == 0 {
                ""
            } else if correct * 100 >= attempts * 80 {
                "strong"
            } else {
                "learning"
            }
        })
    });
    view! {
        <div class="kana-cell" data-mastery=move || mastery.get()>
            <Button class="kana-sound kana-quiet" size=ButtonSize::Small variant=ButtonVariant::Ghost
                accessible_label=format!("Toggle {}", sound.romaji)
                pressed=Signal::derive(move || prefs.with(|p| p.selected.contains(sound.romaji)))
                on_press=Callback::new(move |_| toggle.run(sound.romaji))>
                <span lang="ja">{move || prefs.with(|p| match p.script {
                    Script::Hiragana => sound.hiragana.to_owned(),
                    Script::Katakana => sound.katakana.to_owned(),
                    Script::Both => format!("{} {}", sound.hiragana, sound.katakana),
                })}</span>
                <small>{sound.romaji}</small>
            </Button>
        </div>
    }
}
