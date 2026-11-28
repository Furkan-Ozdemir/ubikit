// SPDX-License-Identifier: GPL-3.0-or-later
//! The Trash through gvfs's trash:/// backend (§8.2): the item count of every
//! mounted volume's trash, its size on disk (Phase 8 §12.2), and emptying it
//! item by item with gio's async API (the same path as Nautilus's "Empty
//! Trash").

use async_trait::async_trait;
use gio::prelude::*;

use super::{Trash, TrashEmptied, TrashError};

const ROOT: &str = "trash:///";
const ITEM_COUNT: &str = "trash::item-count";
/// Children asked for per `next_files` round trip.
const BATCH: i32 = 64;

pub struct GioTrash;

fn root() -> gio::File {
    gio::File::for_uri(ROOT)
}

/// Without gvfs, trash:/// is a dummy file whose every operation is
/// G_IO_ERROR_NOT_SUPPORTED.
fn classify(e: glib::Error) -> TrashError {
    if e.matches(gio::IOErrorEnum::NotSupported) {
        TrashError::Unavailable
    } else {
        TrashError::Failed(e.to_string())
    }
}

#[async_trait(?Send)]
impl Trash for GioTrash {
    async fn item_count(&self) -> Result<u64, TrashError> {
        let info = root()
            .query_info_future(
                ITEM_COUNT,
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
            )
            .await
            .map_err(classify)?;
        if !info.has_attribute(ITEM_COUNT) {
            return Err(TrashError::Unavailable);
        }
        Ok(u64::from(info.attribute_uint32(ITEM_COUNT)))
    }

    async fn empty(&self) -> Result<TrashEmptied, TrashError> {
        let enumerator = root()
            .enumerate_children_future(
                "standard::name",
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                glib::Priority::DEFAULT,
            )
            .await
            .map_err(classify)?;
        // Every top-level item first, so deleting does not disturb the listing.
        let mut items = Vec::new();
        loop {
            let batch = enumerator
                .next_files_future(BATCH, glib::Priority::DEFAULT)
                .await
                .map_err(classify)?;
            if batch.is_empty() {
                break;
            }
            items.extend(batch.iter().map(|info| enumerator.child(info)));
        }
        if let Err(e) = enumerator.close_future(glib::Priority::DEFAULT).await {
            tracing::debug!("cannot close the trash listing: {e}");
        }
        let mut done = TrashEmptied::default();
        for item in items {
            match item.delete_future(glib::Priority::DEFAULT).await {
                Ok(()) => done.removed += 1,
                Err(e) => {
                    tracing::warn!("cannot delete a trash item: {e}");
                    done.failed += 1;
                }
            }
        }
        Ok(done)
    }

    async fn allocated_size(&self) -> Result<u64, TrashError> {
        const ALLOCATED_SIZE: &str = "standard::allocated-size";
        let enumerator = root()
            .enumerate_children_future(
                ALLOCATED_SIZE,
                gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
                glib::Priority::DEFAULT,
            )
            .await
            .map_err(classify)?;
        let mut total = 0u64;
        loop {
            let batch = enumerator
                .next_files_future(BATCH, glib::Priority::DEFAULT)
                .await
                .map_err(classify)?;
            if batch.is_empty() {
                break;
            }
            for info in &batch {
                total = total.saturating_add(info.attribute_uint64(ALLOCATED_SIZE));
            }
        }
        if let Err(e) = enumerator.close_future(glib::Priority::DEFAULT).await {
            tracing::debug!("cannot close the trash listing: {e}");
        }
        Ok(total)
    }
}
