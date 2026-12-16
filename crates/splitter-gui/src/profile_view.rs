use crate::graphics::{Bar, BarList, ColumnChart, Mark, PositionChart};
use crate::language::{ColumnCheckTexts, Texts, texts};
use eframe::egui::{Align, Frame, Grid, Layout, RichText, Ui};
use splitter_core::{
    AmountFilter, AmountSummary, ColumnProfile, FrequentValues, ProfileView, RowFilter,
};

/// One view of a column's profile; a click on a bar or a finding picks the rows it stands for.
pub struct ProfileViewPanel<'a> {
    pub profile: &'a ColumnProfile,
    pub filter: Option<&'a RowFilter>,
}

impl ProfileViewPanel<'_> {
    const SHAPES_SHOWN: usize = 40;
    const AMOUNT_PLACES: usize = 2;
    const STATS_SPACING: [f32; 2] = [24.0, 4.0];
    const SECTION_SPACING: f32 = 8.0;

    pub fn show(&self, ui: &mut Ui, view: ProfileView) -> Option<RowFilter> {
        match view {
            ProfileView::Shapes => self.shapes(ui),
            ProfileView::Distribution => self.distribution(ui),
            ProfileView::Positions => self.positions(ui),
            ProfileView::FrequentValues => self.frequent_values(ui),
            ProfileView::Characters => self.characters(ui),
            ProfileView::Parts => self.parts(ui),
            ProfileView::Spellings => self.spellings(ui),
            ProfileView::Lengths => self.lengths(ui),
        }
    }

    fn says() -> &'static ColumnCheckTexts {
        &texts().column_check
    }

    fn is_active(&self, filter: &RowFilter) -> bool {
        self.filter == Some(filter)
    }

    /// Bars that each stand for the rows of a filter; returns the filter of the bar clicked.
    fn bar_list(
        &self,
        ui: &mut Ui,
        bars: Vec<(Bar, RowFilter)>,
        monospace: bool,
    ) -> Option<RowFilter> {
        let (bars, filters): (Vec<Bar>, Vec<RowFilter>) = bars
            .into_iter()
            .map(|(mut bar, filter)| {
                bar.active = self.is_active(&filter);
                (bar, filter)
            })
            .unzip();
        let clicked = BarList {
            bars: &bars,
            monospace,
            hint: Self::says().click_to_filter,
            count: &|rows| texts().number(rows),
        }
        .show(ui)?;
        filters.into_iter().nth(clicked)
    }

    fn finding_link(&self, ui: &mut Ui, text: String, filter: RowFilter) -> Option<RowFilter> {
        let text = RichText::new(text).color(ui.visuals().warn_fg_color);
        let link = ui.selectable_label(self.is_active(&filter), text);
        link.on_hover_text(Self::says().click_to_filter)
            .clicked()
            .then_some(filter)
    }

    fn shapes(&self, ui: &mut Ui) -> Option<RowFilter> {
        ui.weak(Self::says().shapes_legend);
        let shapes = self.profile.shapes();
        let rare: Vec<_> = shapes.rare().map(|count| &count.shape).collect();
        let bars = shapes
            .counts()
            .iter()
            .take(Self::SHAPES_SHOWN)
            .map(|count| {
                let bar = Bar {
                    label: count.shape.compact_display(),
                    rows: count.row_count(),
                    share: shapes.share(count),
                    unusual: rare.contains(&&count.shape),
                    active: false,
                };
                (bar, RowFilter::Shapes(vec![count.shape.clone()]))
            })
            .collect();
        self.bar_list(ui, bars, true)
    }

    fn distribution(&self, ui: &mut Ui) -> Option<RowFilter> {
        let amounts = self.profile.amounts()?;
        let mark = amounts.mark();
        let says = Self::says();
        ui.weak(says.distribution_legend.fill(&[&mark.character()]));
        let usual = amounts.quartiles().usual();
        let (bars, filters): (Vec<Bar>, Vec<RowFilter>) = amounts
            .bins()
            .iter()
            .map(|bin| {
                let range = bin.range;
                let filter = RowFilter::Amount {
                    mark,
                    filter: AmountFilter::Within(range),
                };
                let label = format!(
                    "{} – {} · {}",
                    Self::amount(range.min),
                    Self::amount(range.max),
                    texts().rows.of(bin.rows)
                );
                let bar = Bar {
                    label,
                    rows: bin.rows,
                    share: 0.0,
                    unusual: !usual.contains(range.min) && !usual.contains(range.max),
                    active: self.is_active(&filter),
                };
                (bar, filter)
            })
            .unzip();
        let clicked = ColumnChart { bars: &bars }
            .show(ui)
            .and_then(|index| filters.into_iter().nth(index));
        ui.horizontal(|ui| {
            ui.weak(Self::amount(amounts.smallest()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(Self::amount(amounts.largest()));
            });
        });
        ui.add_space(Self::SECTION_SPACING);
        Self::amount_stats(ui, amounts);
        ui.add_space(Self::SECTION_SPACING);
        let zero = RowFilter::Amount {
            mark,
            filter: AmountFilter::zero(),
        };
        let findings = [
            (amounts.zero_rows(), &says.zero_amounts, zero),
            (
                amounts.outlier_rows(),
                &says.outliers,
                RowFilter::Amount {
                    mark,
                    filter: amounts.outliers(),
                },
            ),
            (
                amounts.unreadable_rows(),
                &says.unreadable_values,
                RowFilter::Amount {
                    mark,
                    filter: AmountFilter::Unreadable,
                },
            ),
        ];
        let link = findings
            .into_iter()
            .filter(|(rows, _, _)| *rows > 0)
            .filter_map(|(rows, sentence, filter)| {
                self.finding_link(ui, sentence.fill(&[&texts().number(rows)]), filter)
            })
            .last();
        clicked.or(link)
    }

    fn amount(value: f64) -> String {
        texts().decimal(value, Self::AMOUNT_PLACES)
    }

    fn amount_stats(ui: &mut Ui, amounts: &AmountSummary) {
        let says = Self::says();
        let quartiles = amounts.quartiles();
        let stats = [
            (says.smallest, amounts.smallest()),
            (says.lower_quartile, quartiles.lower),
            (says.median, quartiles.median),
            (says.upper_quartile, quartiles.upper),
            (says.largest, amounts.largest()),
        ];
        Grid::new("amount_stats")
            .num_columns(2)
            .spacing(Self::STATS_SPACING)
            .show(ui, |ui| {
                for (label, value) in stats {
                    ui.weak(label);
                    ui.monospace(Self::amount(value));
                    ui.end_row();
                }
            });
    }

    fn positions(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        let positions = self.profile.positions();
        ui.weak(says.positions_legend);
        let (blocks, filters): (Vec<Bar>, Vec<RowFilter>) = positions
            .blocks()
            .iter()
            .map(|block| {
                let filter = RowFilter::Block(block.rows.clone());
                let label = says.block_hint.fill(&[
                    &texts().number(block.rows.start + 1),
                    &texts().number(block.rows.end),
                    &texts().number(block.marked),
                ]);
                let bar = Bar {
                    label,
                    rows: block.marked,
                    share: 0.0,
                    unusual: block.marked > 0,
                    active: self.is_active(&filter),
                };
                (bar, filter)
            })
            .unzip();
        let clicked = PositionChart { blocks: &blocks }
            .show(ui)
            .and_then(|index| filters.into_iter().nth(index));
        ui.horizontal(|ui| {
            ui.weak(says.first_row);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(texts().rows.of(self.profile.rows()));
            });
        });
        ui.add_space(Self::SECTION_SPACING);
        let link = match positions.cluster() {
            _ if positions.marked_rows() == 0 => {
                ui.weak(says.positions_none);
                None
            }
            Some(rows) => {
                let marked_inside: usize = positions
                    .blocks()
                    .iter()
                    .filter(|block| rows.contains(&block.rows.start))
                    .map(|block| block.marked)
                    .sum();
                let sentence = says.positions_cluster.fill(&[
                    &texts().number(marked_inside),
                    &texts().number(positions.marked_rows()),
                    &texts().number(rows.start + 1),
                    &texts().number(rows.end),
                ]);
                self.finding_link(ui, sentence, RowFilter::Block(rows))
            }
            None => {
                ui.weak(says.positions_spread);
                None
            }
        };
        clicked.or(link)
    }

    fn frequent_values(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        let frequent = self.profile.frequent();
        ui.weak(says.frequent_legend);
        ui.label(texts().distinct.of(frequent.distinct()));
        let repeated: Vec<_> = frequent
            .top()
            .iter()
            .filter(|count| count.rows > 1)
            .collect();
        let unlisted_placeholders = frequent.placeholders().iter().filter(|placeholder| {
            !repeated
                .iter()
                .any(|count| count.value == placeholder.value)
        });
        let shown: Vec<_> = repeated
            .iter()
            .copied()
            .chain(unlisted_placeholders)
            .collect();
        if shown.is_empty() {
            ui.weak(says.no_repeated_value);
            return None;
        }
        let most = shown
            .iter()
            .map(|count| count.rows)
            .max()
            .unwrap_or_default();
        let bars = shown
            .into_iter()
            .map(|count| {
                let bar = Bar {
                    label: count.value.clone(),
                    rows: count.rows,
                    share: count.rows as f64 / most as f64,
                    unusual: FrequentValues::is_placeholder(&count.value),
                    active: false,
                };
                (bar, RowFilter::Values(vec![count.value.clone()]))
            })
            .collect();
        self.bar_list(ui, bars, true)
    }

    fn characters(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        ui.weak(says.characters_legend);
        ui.add_space(Self::SECTION_SPACING);
        let mut clicked = None;
        for &(issue, rows) in self.profile.characters().checks() {
            ui.horizontal(|ui| {
                let name = says.issue(issue);
                if rows == 0 {
                    ui.add(Mark::Done);
                    ui.weak(format!("{name}: {}", says.none));
                    return;
                }
                let found = format!("{name}: {}", says.values.of(rows));
                ui.label(RichText::new(found).color(ui.visuals().warn_fg_color));
                let filter = RowFilter::Characters(vec![issue]);
                if ui
                    .selectable_label(self.is_active(&filter), says.show)
                    .clicked()
                {
                    clicked = Some(filter);
                }
            });
        }
        clicked
    }

    fn parts(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        let parts = self.profile.parts();
        ui.weak(says.parts_legend);
        let per_value = texts().decimal(parts.parts_per_value(), Texts::ONE_PLACE);
        ui.label(says.parts_per_value.fill(&[&per_value]));
        let bars = parts
            .counts()
            .iter()
            .map(|count| {
                let bar = Bar {
                    label: says.part(count.kind),
                    rows: count.rows,
                    share: parts.share(count),
                    unusual: parts.is_rare(count),
                    active: false,
                };
                (bar, RowFilter::Part(count.kind))
            })
            .collect();
        self.bar_list(ui, bars, false)
    }

    fn spellings(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        ui.weak(says.spellings_legend);
        let groups = self.profile.spellings().groups();
        if groups.is_empty() {
            ui.add_space(Self::SECTION_SPACING);
            ui.weak(says.spellings_none);
            return None;
        }
        let mut clicked = None;
        for group in groups {
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let usual = RowFilter::Spellings(vec![group.usual.clone()]);
                    let text =
                        RichText::new(format!("{} {}", group.usual, texts().number(group.rows)));
                    if ui
                        .selectable_label(self.is_active(&usual), text.monospace())
                        .clicked()
                    {
                        clicked = Some(usual);
                    }
                    ui.weak("‹");
                    for variant in &group.variants {
                        let written = RowFilter::Spellings(vec![variant.spelling.clone()]);
                        let text = RichText::new(format!("{} {}", variant.spelling, variant.rows))
                            .monospace()
                            .color(ui.visuals().warn_fg_color);
                        if ui
                            .selectable_label(self.is_active(&written), text)
                            .clicked()
                        {
                            clicked = Some(written);
                        }
                    }
                });
            });
        }
        clicked
    }

    fn lengths(&self, ui: &mut Ui) -> Option<RowFilter> {
        let says = Self::says();
        let lengths = self.profile.lengths();
        ui.weak(says.lengths_legend);
        let (bars, filters): (Vec<Bar>, Vec<RowFilter>) = lengths
            .bins()
            .iter()
            .map(|bin| {
                let filter = RowFilter::Length(bin.lengths.clone());
                let label = says.length_hint.fill(&[
                    bin.lengths.start(),
                    bin.lengths.end(),
                    &texts().number(bin.rows),
                ]);
                let bar = Bar {
                    label,
                    rows: bin.rows,
                    share: 0.0,
                    unusual: false,
                    active: self.is_active(&filter),
                };
                (bar, filter)
            })
            .unzip();
        let clicked = ColumnChart { bars: &bars }
            .show(ui)
            .and_then(|index| filters.into_iter().nth(index));
        if let (Some(first), Some(last)) = (lengths.bins().first(), lengths.bins().last()) {
            ui.horizontal(|ui| {
                ui.weak(first.lengths.start().to_string());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.weak(last.lengths.end().to_string());
                });
            });
        }
        if let Some(quartiles) = lengths.quartiles() {
            ui.add_space(Self::SECTION_SPACING);
            let median = texts().decimal(quartiles.median, Texts::ONE_PLACE);
            ui.label(
                says.lengths_summary
                    .fill(&[&median, &texts().number(lengths.long_rows())]),
            );
        }
        clicked
    }
}
