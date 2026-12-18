use super::*;

/// Whether `node` carries a transform that changes scrollable overflow independently of layout frames, as the kernel
/// counts one (`NodeRef::has_transform`): a restyle that adds or clears one measures its scrollers again.
pub(in crate::host) fn has_overflow_transform(node: &NodeRef<'_>) -> bool {
    node.has_transform()
}

impl<D: DataSource> Host<D> {
    /// Queue ancestor scrollers above `id` so their `content` extent recomputes
    /// when a descendant's transform, clipping wrapper or visibility changes
    /// without moving layout frames.
    pub(in crate::host) fn queue_ancestor_scrollers(&mut self, id: ViewId) {
        let kernel = self.runner.kernel();
        let mut at = kernel.node(id).and_then(|n| n.parent);
        while let Some(node) = at.and_then(|a| kernel.node(a)) {
            if style::effective_overflow(&node) != (Overflow::Visible, Overflow::Visible)
                || node.parent.is_none()
            {
                self.pending_layout.insert(node.key);
            }
            if kernel.host_block(node.id).is_some() {
                break;
            }
            at = node.parent;
        }
    }

    /// A layout change can change an ancestor's fit without moving its frame or changing its rounded content extent.
    /// Start with the kernel's invalidated and updated nodes. Keep walking above clips because they can leave one
    /// axis visible or let an out-of-flow descendant escape.
    pub(in crate::host) fn queue_overflow_ancestors(
        &mut self,
        keys: impl IntoIterator<Item = exact_kernel::NodeKey>,
    ) {
        let kernel = self.runner.kernel();
        let mut seen = IdSet::default();
        for key in keys {
            let mut at = kernel
                .node_by_key(key)
                .filter(|n| kernel.host_block(n.id).is_none())
                .and_then(|n| n.parent);
            while let Some(node) = at.and_then(|a| kernel.node(a)) {
                if !seen.insert(node.id) {
                    break;
                }
                if style::effective_overflow(&node) != (Overflow::Visible, Overflow::Visible) {
                    self.pending_layout.insert(node.key);
                }
                if kernel.host_block(node.id).is_some() {
                    break;
                }
                at = node.parent;
            }
        }
    }

    /// Queue ancestor scrollers and roots above `keys` that contain a
    /// transformed descendant, so their `content` extent recomputes when a
    /// descendant moves, resizes, or changes styles inside a transformed subtree
    /// without changing the scroller's own layout frame or Taffy content.
    pub(in crate::host) fn queue_transformed_scrollers(
        &mut self,
        keys: impl IntoIterator<Item = exact_kernel::NodeKey>,
    ) {
        let kernel = self.runner.kernel();
        if !kernel.has_overflow_transform() {
            return;
        }
        let mut seen = IdSet::default();
        for key in keys {
            let mut at = kernel.node_by_key(key).and_then(|n| n.parent);
            while let Some(node) = at.and_then(|a| kernel.node(a)) {
                if !seen.insert(node.id) {
                    break;
                }
                let is_root = node.parent.is_none();
                if (style::effective_overflow(&node) != (Overflow::Visible, Overflow::Visible)
                    || is_root)
                    && !self.pending_layout.contains(&node.key)
                    && (kernel.has_scroll_transform_descendant(node.key)
                        || (is_root && has_overflow_transform(&node)))
                {
                    self.pending_layout.insert(node.key);
                }
                if kernel.host_block(node.id).is_some() {
                    break;
                }
                at = node.parent;
            }
        }
    }

    /// Update `id`'s overflow-transform state and queue ancestor scrollers if it
    /// has one, just cleared one, sits above a transformed descendant, or sits
    /// inside a scroller with a transformed descendant.
    pub(in crate::host) fn note_overflow_transform(&mut self, id: ViewId) {
        let Some(node) = self.runner.kernel().node(id) else {
            return;
        };
        let key = node.key;
        let is_root = node.parent.is_none();
        let now = has_overflow_transform(&node);
        let was = self.mirror.get_mut(&id).is_some_and(|m| {
            let prev = m.overflow_transform;
            m.overflow_transform = now;
            prev
        });
        if was || now || self.runner.kernel().has_scroll_transform_descendant(key) {
            if is_root && (was || now) {
                self.pending_layout.insert(key);
            }
            self.queue_ancestor_scrollers(id);
        } else {
            self.queue_transformed_scrollers([key]);
        }
    }
}

/// Natural scrollable overflow origin and total extent `(min_x, min_y, width, height)`,
/// including padding and descendants. On a normal axis `min == 0` and `width`/`height`
/// is the positive overflow extent. On a reversed axis (`column-reverse`, `row-reverse`,
/// `wrap-reverse`, RTL), `min <= 0` is the negative scroll bound past the box's start
/// and `width`/`height` is the total scrollable span `frame - min`.
pub(crate) fn content_extent(node: &NodeRef<'_>, kernel: &Kernel) -> (f32, f32, f32, f32) {
    let (pl, pt, pr, pb) = kernel.layout_padding(node.key).unwrap_or_default();
    let (_, _, br, bb) = kernel.resolved_border(node.key).unwrap_or_default();
    let [rev_x, rev_y] = node.content_reversed();
    let port = kernel.laid_out_scrollport(node.key).unwrap_or(node.frame);
    let (ox, oy) = (port.x - node.frame.x, port.y - node.frame.y);
    // Below a scaled, `translate_z` or listed box, use the kernel's transformed
    // bounds directly so end padding is not re-applied after relative offsets
    // and transformed or out-of-flow children are not re-added untransformed.
    // On non-reversed axes, Apple's scroll views size to the border box while
    // children sit at border-box coordinates, so add the end border (`br`/`bb`)
    // to keep the scroll range equal to CSS `scrollWidth - clientWidth`.
    // A reversed axis's origin is the kernel's edge past the port's start as it measured it: rebuilt from 32-bit
    // widths, half a point of overflow comes out a hair over.
    if let Some([x0, y0, x1, y1]) = kernel.transformed_overflow_bounds(node.key, true) {
        let min_x = if rev_x { (x0 - ox).min(0.0) } else { 0.0 };
        let min_y = if rev_y { (y0 - oy).min(0.0) } else { 0.0 };
        return (
            min_x,
            min_y,
            if rev_x {
                node.frame.width - min_x
            } else {
                x1 + br
            },
            if rev_y {
                node.frame.height - min_y
            } else {
                y1 + bb
            },
        );
    }
    let content = node.content;
    let mut min_x = if rev_x {
        (port.width - content.0).min(0.0)
    } else {
        0.0
    };
    let mut min_y = if rev_y {
        (port.height - content.1).min(0.0)
    } else {
        0.0
    };
    let mut max_x = if rev_x {
        node.frame.width
    } else {
        ox + content.0 + br
    };
    let mut max_y = if rev_y {
        node.frame.height
    } else {
        oy + content.1 + bb
    };
    for child in node.children() {
        // Skip what the host places elsewhere and what the last layout hid, as `scroll_max` does: a hidden child's empty
        // frame at the origin would reach back across the start padding of content that flows from its end
        let own = |c: &NodeRef<'_>| {
            kernel.host_block(c.id).is_some()
                || super::layout::closed::fixed_elsewhere(c, node.id)
                || kernel
                    .arena()
                    .flags(c.key.index)
                    .has(exact_kernel::NodeFlags::HIDDEN)
        };
        if let Some(c) = kernel.node(child).filter(|c| !own(c)) {
            let (left, top, right, bottom) = if c.layout_position().is_out_of_flow() {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                (pl, pt, pr, pb)
            };
            let cx = c.frame.x - node.frame.x;
            let cy = c.frame.y - node.frame.y;
            if rev_x {
                min_x = min_x.min(cx - ox - left);
            } else {
                max_x = max_x.max(cx + c.frame.width + right + br);
            }
            if rev_y {
                min_y = min_y.min(cy - oy - top);
            } else {
                max_y = max_y.max(cy + c.frame.height + bottom + bb);
            }
        }
    }
    (
        min_x,
        min_y,
        if rev_x { max_x - min_x } else { max_x },
        if rev_y { max_y - min_y } else { max_y },
    )
}

pub(crate) fn push_content_op(
    out: &mut String,
    id: u32,
    (x, y, w, h): (f32, f32, f32, f32),
    fit_height: Option<f32>,
    fits: Option<[bool; 2]>,
) {
    out.push_str("{\"op\":\"content\",\"id\":");
    crate::style::push_int(out, i64::from(id));
    if x != 0.0 {
        out.push_str(",\"x\":");
        crate::style::push_num(out, x);
    }
    if y != 0.0 {
        out.push_str(",\"y\":");
        crate::style::push_num(out, y);
    }
    out.push_str(",\"w\":");
    crate::style::push_num(out, w);
    out.push_str(",\"h\":");
    crate::style::push_num(out, h);
    if let Some(fh) = fit_height {
        out.push_str(",\"fitHeight\":");
        crate::style::push_num(out, fh);
    }
    if let Some([fits_x, fits_y]) = fits {
        out.push_str(if fits_x {
            ",\"fitsX\":true"
        } else {
            ",\"fitsX\":false"
        });
        out.push_str(if fits_y {
            ",\"fitsY\":true"
        } else {
            ",\"fitsY\":false"
        });
    }
    out.push('}');
}

/// Whether a root with `overflow` exposes overflow to the document viewport:
/// both axes visible, or one axis `clip` with the other `visible` (neither
/// scrolling nor clipping both axes).
pub(super) fn emits_document_extent(overflow: (Overflow, Overflow)) -> bool {
    matches!(
        overflow,
        (Overflow::Visible, Overflow::Visible | Overflow::Clip)
            | (Overflow::Clip, Overflow::Visible)
    )
}

/// What a non-scrolling root adds to the document: its border box and every
/// laid-out box below it on each visible axis, down to a box that clips or
/// scrolls (whose own box counts, not what it holds), as a browser's viewport
/// scrolls the root element's overflow (CSS Overflow 3 §2.2). On a clipped axis
/// (one-axis `clip`) the extent stays at `[0, width]` or `[0, height]`. The
/// root's end padding is not added: the viewport is the scroll container, not
/// the root. A box in another containing block, the top layer, an `svg`'s
/// inside and the head are elsewhere. Below a scaled or listed box (or on a
/// transformed root) it is the overflow layout would give with the transforms.
/// `[x0, y0, x1, y1]` in the root's border-box coordinates: the presenter
/// projects the root's own transform, which can bring overflow before the
/// root's origin into the document.
pub(in crate::host) fn document_extent(root: &NodeRef<'_>, kernel: &Kernel) -> [f32; 4] {
    let (ox, oy) = style::effective_overflow(root);
    let (w, h) = (root.frame.width, root.frame.height);
    let clip_axes = |[x0, y0, x1, y1]: [f32; 4]| {
        let (x0, x1) = if ox == Overflow::Visible {
            (x0.min(0.0), w.max(x1))
        } else {
            (0.0, w)
        };
        let (y0, y1) = if oy == Overflow::Visible {
            (y0.min(0.0), h.max(y1))
        } else {
            (0.0, h)
        };
        [x0, y0, x1, y1]
    };
    if let Some(bounds) = kernel.transformed_overflow_bounds(root.key, false) {
        return clip_axes(bounds);
    }
    let (x0, y0) = (root.frame.x, root.frame.y);
    let [mut left, mut top] = [0.0_f32; 2];
    let (mut right, mut bottom) = (w, h);
    let mut below = root.children();
    while let Some(id) = below.pop() {
        let Some(c) = kernel.node(id) else { continue };
        let elsewhere = kernel.host_block(id).is_some()
            || c.fixed_containing_block() == Some(exact_kernel::FixedContainingBlock::Viewport)
            || c.node_type.is_svg_element()
            || c.node_type.is_metadata()
            || c.props.str(PropId::SemanticTag) == Some("dialog")
            || c.props.str(PropId::Popover).is_some();
        if elsewhere {
            continue;
        }
        // An empty box adds nothing, as Chromium's rectangle union skips one; what it holds may.
        if c.frame.width > 0.0 && c.frame.height > 0.0 {
            (left, top) = (left.min(c.frame.x - x0), top.min(c.frame.y - y0));
            right = right.max(c.frame.x - x0 + c.frame.width);
            bottom = bottom.max(c.frame.y - y0 + c.frame.height);
        }
        if style::effective_overflow(&c) == (Overflow::Visible, Overflow::Visible) {
            below.extend(c.children());
        }
    }
    clip_axes([left, top, right, bottom])
}

#[cfg(test)]
#[path = "scroll_overflow_tests.rs"]
mod tests;
