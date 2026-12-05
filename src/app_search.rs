use std::path::PathBuf;

use iced::window;

use crate::{
    app_constants::{PREVIEW_PLAYER_ID, SEARCH_PAGE_SIZE},
    app_helpers::page_start_for_total,
    db, App, InstantView, LoadedTrack, Message, TrackPickerState, WindowKind,
};

impl App {
    pub(crate) fn reload_search_tracks_from_db(&mut self) {
        let Some(db) = &self.db else {
            self.search_tracks.clear();
            self.search_total_rows = 0;
            return;
        };

        match db.search_tracks_page(
            &self.search_query,
            self.search_category.id,
            self.search_subcategory.id,
            self.search_genre.id,
            self.search_page_start,
            SEARCH_PAGE_SIZE,
        ) {
            Ok((mut tracks, total_rows)) => {
                let last_start = page_start_for_total(total_rows);
                if self.search_page_start > last_start {
                    self.search_page_start = last_start;
                    match db.search_tracks_page(
                        &self.search_query,
                        self.search_category.id,
                        self.search_subcategory.id,
                        self.search_genre.id,
                        self.search_page_start,
                        SEARCH_PAGE_SIZE,
                    ) {
                        Ok((last_page_tracks, _)) => tracks = last_page_tracks,
                        Err(error) => {
                            self.status = format!("Search reload failed: {error}");
                            return;
                        }
                    }
                }
                self.search_tracks = tracks;
                self.search_total_rows = total_rows;
                if self.selected_search_track_id.is_some_and(|selected_id| {
                    !self
                        .search_tracks
                        .iter()
                        .any(|track| track.id == selected_id)
                }) {
                    self.selected_search_track_id = None;
                }
            }
            Err(error) => self.status = format!("Search reload failed: {error}"),
        }
    }

    pub(crate) fn reload_picker_tracks_from_db(&mut self, window_id: window::Id) {
        let Some(db) = self.db.clone() else {
            if let Some(picker) = self.track_picker_mut(window_id) {
                picker.tracks.clear();
                picker.total_rows = 0;
            }
            return;
        };

        let Some(picker) = self.track_picker(window_id) else {
            return;
        };
        let query = picker.search_query.clone();
        let category_id = picker.search_category.id;
        let subcategory_id = picker.search_subcategory.id;
        let genre_id = picker.search_genre.id;
        let page_start = picker.page_start;

        match db.search_tracks_page(
            &query,
            category_id,
            subcategory_id,
            genre_id,
            page_start,
            SEARCH_PAGE_SIZE,
        ) {
            Ok((mut tracks, total_rows)) => {
                let last_start = page_start_for_total(total_rows);
                let effective_page_start = page_start.min(last_start);
                if page_start > last_start {
                    match db.search_tracks_page(
                        &query,
                        category_id,
                        subcategory_id,
                        genre_id,
                        effective_page_start,
                        SEARCH_PAGE_SIZE,
                    ) {
                        Ok((last_page_tracks, _)) => tracks = last_page_tracks,
                        Err(error) => {
                            self.status = format!("Picker reload failed: {error}");
                            return;
                        }
                    }
                }
                if let Some(picker) = self.track_picker_mut(window_id) {
                    picker.tracks = tracks;
                    picker.total_rows = total_rows;
                    picker.page_start = effective_page_start;
                    if picker.selected_track_id.is_some_and(|selected_id| {
                        !picker.tracks.iter().any(|track| track.id == selected_id)
                    }) {
                        picker.selected_track_id = None;
                    }
                }
            }
            Err(error) => self.status = format!("Picker reload failed: {error}"),
        }
    }

    pub(crate) fn search_track_path(&self, track_id: i32) -> Option<PathBuf> {
        let track = self.search_track(track_id)?;
        let path = track.path.trim();

        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    pub(crate) fn search_track_cue_in(&self, track_id: i32) -> std::time::Duration {
        self.search_track(track_id)
            .map(|track| track.cue_in)
            .unwrap_or_default()
    }

    pub(crate) fn loaded_track(&self, track_id: i32) -> Option<LoadedTrack> {
        let track = self.search_track(track_id)?;
        Some(LoadedTrack {
            id: track.id,
            artist: track.artist_name.clone(),
            title: track.title.clone(),
            duration: track.duration,
            cue_in: track.cue_in,
            path: PathBuf::from(track.path.trim()),
        })
    }

    pub(crate) fn search_track(&self, track_id: i32) -> Option<db::SearchTrack> {
        self.search_tracks
            .iter()
            .find(|track| track.id == track_id)
            .cloned()
            .or_else(|| {
                self.windows.values().find_map(|window| match window {
                    WindowKind::TrackPicker(picker) => picker
                        .tracks
                        .iter()
                        .find(|track| track.id == track_id)
                        .cloned(),
                    WindowKind::Main => None,
                })
            })
            .or_else(|| {
                self.db
                    .as_ref()
                    .and_then(|db| db.search_track(track_id).ok().flatten())
            })
    }

    pub(crate) fn visible_subcategories(&self) -> Vec<db::FilterOption> {
        self.search_subcategories
            .iter()
            .filter(|option| {
                option.id.is_none() || self.search_category.matches_id(option.parent_id)
            })
            .cloned()
            .collect()
    }

    pub(crate) fn picker_visible_subcategories(
        &self,
        picker: &TrackPickerState,
    ) -> Vec<db::FilterOption> {
        self.search_subcategories
            .iter()
            .filter(|option| {
                option.id.is_none() || picker.search_category.matches_id(option.parent_id)
            })
            .cloned()
            .collect()
    }

    pub(crate) fn last_search_page_start(&self) -> usize {
        page_start_for_total(self.search_total_rows)
    }

    pub(crate) fn last_picker_page_start(&self, picker: &TrackPickerState) -> usize {
        page_start_for_total(picker.total_rows)
    }
}

pub(crate) fn search_results_scroll_id() -> iced::widget::scrollable::Id {
    iced::widget::scrollable::Id::new("search-results")
}

impl App {
    /// Moves the search selection by one row (`step` < 0: up), crossing
    /// page boundaries, and keeps the selected row visible.
    pub(crate) fn step_search_selection(&mut self, step: i32) -> iced::Task<Message> {
        use iced::widget::scrollable;

        if self.instant_view != InstantView::Search {
            self.instant_view = InstantView::Search;
            self.reload_search_tracks_from_db();
        }
        if self.search_tracks.is_empty() {
            return iced::Task::none();
        }

        let current = self
            .selected_search_track_id
            .and_then(|id| self.search_tracks.iter().position(|track| track.id == id));
        let index = match current {
            // First press, up or down: start from the first row.
            None => 0,
            Some(index) if step > 0 && index + 1 >= self.search_tracks.len() => {
                let last_start = self.last_search_page_start();
                if self.search_page_start >= last_start {
                    index
                } else {
                    self.search_page_start =
                        (self.search_page_start + SEARCH_PAGE_SIZE).min(last_start);
                    self.reload_search_tracks_from_db();
                    0
                }
            }
            Some(0) if step < 0 => {
                if self.search_page_start == 0 {
                    0
                } else {
                    self.search_page_start =
                        self.search_page_start.saturating_sub(SEARCH_PAGE_SIZE);
                    self.reload_search_tracks_from_db();
                    self.search_tracks.len().saturating_sub(1)
                }
            }
            Some(index) if step > 0 => index + 1,
            Some(index) => index - 1,
        };

        let Some(track) = self.search_tracks.get(index) else {
            return iced::Task::none();
        };
        self.selected_search_track_id = Some(track.id);

        let last = self.search_tracks.len().saturating_sub(1).max(1);
        scrollable::snap_to(
            search_results_scroll_id(),
            scrollable::RelativeOffset {
                x: 0.0,
                y: index as f32 / last as f32,
            },
        )
    }
}

impl App {
    /// Track of the search panel currently loaded in the preview player.
    pub(crate) fn search_previewing_track_id(&self) -> Option<i32> {
        self.search_preview_track_id
            .filter(|_| self.audio.player(PREVIEW_PLAYER_ID).is_active())
    }
}
