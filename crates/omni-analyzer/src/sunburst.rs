//! Turning a tree into the shapes a chart can draw.
//!
//! Both layouts are pure functions of a node list, so the UI can compute them
//! once per scan and then just paint — no geometry work per frame.

use serde::{Deserialize, Serialize};

/// One node of the space tree.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TreeNode {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub is_dir: bool,
    pub depth: u8,
    /// Sunburst geometry: where this node's arc starts and how wide it is, in
    /// turns (0..1). Root is the full circle.
    pub arc_start: f32,
    pub arc_len: f32,
    /// Treemap geometry within the unit square.
    pub rect: [f32; 4],
}

/// A whole tree, flattened in draw order (parents before children).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TreeLayout {
    pub nodes: Vec<TreeNode>,
    pub total_bytes: u64,
    pub depth: u8,
}

impl TreeLayout {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() || self.total_bytes == 0
    }

    /// The top-level arcs, which is what the legend shows.
    pub fn top_level(&self) -> Vec<&TreeNode> {
        self.nodes.iter().filter(|n| n.depth == 0).collect()
    }
}

/// Build the sunburst: each level fills the parent's arc in proportion to bytes.
///
/// `children` returns the immediate children of a path. Children smaller than
/// `min_share` of the root are merged into one "other" node per level, so a
/// million tiny files do not produce a million arcs.
pub fn build_sunburst(
    root_label: &str,
    total_bytes: u64,
    children: impl Fn(&str) -> Vec<TreeNode>,
    max_depth: u8,
    min_share: f32,
) -> TreeLayout {
    let mut layout = TreeLayout {
        total_bytes,
        depth: 0,
        nodes: Vec::new(),
    };
    if total_bytes == 0 {
        return layout;
    }
    // The root itself covers the whole circle.
    layout.nodes.push(TreeNode {
        name: root_label.to_string(),
        path: String::new(),
        bytes: total_bytes,
        files: 0,
        is_dir: true,
        depth: 0,
        arc_start: 0.0,
        arc_len: 1.0,
        rect: [0.0, 0.0, 1.0, 1.0],
    });

    let mut frontier: Vec<(String, f32, f32)> = vec![(String::new(), 0.0, 1.0)];
    for depth in 1..=max_depth {
        let mut next = Vec::new();
        for (path, start, len) in frontier {
            let kids = children(&path);
            if kids.is_empty() {
                continue;
            }
            let sum: u64 = kids.iter().map(|k| k.bytes).sum::<u64>().max(1);
            let mut cursor = start;
            let mut kept_bytes = 0u64;
            let mut folded = false;
            let mut kept: Vec<TreeNode> = Vec::new();
            for mut kid in kids {
                let share = kid.bytes as f32 / sum as f32;
                // Fold the long tail into one bucket per parent.
                if share < min_share && len > 0.01 {
                    folded = true;
                    continue;
                }
                let width = len * share;
                kid.depth = depth;
                kid.arc_start = cursor;
                kid.arc_len = width;
                cursor += width;
                next.push((kid.path.clone(), kid.arc_start, kid.arc_len));
                kept_bytes += kid.bytes;
                kept.push(kid);
            }
            // Anything folded away still occupies real space, so it gets one
            // "other" arc per parent rather than silently vanishing.
            if folded {
                let rest = sum.saturating_sub(kept_bytes);
                if rest > 0 {
                    let width = len * (rest as f32 / sum as f32);
                    kept.push(TreeNode {
                        name: "other".into(),
                        path: format!("{path}\u{1}other"),
                        bytes: rest,
                        files: 0,
                        is_dir: true,
                        depth,
                        arc_start: cursor,
                        arc_len: width,
                        rect: [0.0, 0.0, 0.0, 0.0],
                    });
                }
            }
            layout.nodes.extend(kept);
        }
        layout.depth = depth;
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    // Largest first within each ring, which is how people read a sunburst.
    layout
        .nodes
        .sort_by(|a, b| a.depth.cmp(&b.depth).then_with(|| b.bytes.cmp(&a.bytes)));
    layout
}

/// Squarified treemap of `items` into the unit square.
///
/// Returns a rect per item, in the same order as the input. Items are consumed
/// largest-first, which is what makes squarified layout look tidy.
pub fn squarify(items: &[u64], width: f32, height: f32) -> Vec<[f32; 4]> {
    let total: u64 = items.iter().sum();
    if total == 0 || items.is_empty() {
        return vec![[0.0; 4]; items.len()];
    }

    // Sort indices by size desc but return rects in input order.
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[b].cmp(&items[a]));

    let scale = (width * height) / total as f32;
    let areas: Vec<f32> = order.iter().map(|&i| items[i] as f32 * scale).collect();

    let mut rects = vec![[0.0f32; 4]; items.len()];
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut w = width;
    let mut h = height;
    let mut i = 0usize;

    while i < areas.len() {
        if w <= 0.0 || h <= 0.0 {
            break;
        }
        // Build a row along the shorter side.
        let horizontal = w >= h;
        let side = if horizontal { h } else { w };
        let mut row: Vec<usize> = Vec::new();
        let mut row_area = 0.0f32;
        let mut best_ratio = f32::INFINITY;

        while i < areas.len() {
            let candidate_area = row_area + areas[i];
            let row_len = candidate_area / side;
            // Worst aspect ratio in this row.
            let mut worst: f32 = 0.0;
            for &j in row.iter().chain(std::iter::once(&i)) {
                let item_len = areas[j] / row_len.max(1e-6);
                let ratio = (row_len / item_len.max(1e-6)).max(item_len / row_len.max(1e-6));
                worst = worst.max(ratio);
            }
            if row.is_empty() || worst <= best_ratio {
                best_ratio = worst;
                row_area = candidate_area;
                row.push(i);
                i += 1;
            } else {
                break;
            }
        }

        // Lay the row out.
        let row_len = (row_area / side).max(1e-6);
        let mut cursor = if horizontal { y } else { x };
        for &j in &row {
            let item_len = areas[j] / row_len;
            let idx = order[j];
            if horizontal {
                rects[idx] = [x, cursor, row_len, item_len];
                cursor += item_len;
            } else {
                rects[idx] = [cursor, y, item_len, row_len];
                cursor += item_len;
            }
        }
        if horizontal {
            x += row_len;
            w -= row_len;
        } else {
            y += row_len;
            h -= row_len;
        }
    }
    rects
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, bytes: u64) -> TreeNode {
        TreeNode {
            name: name.into(),
            path: name.into(),
            bytes,
            ..Default::default()
        }
    }

    #[test]
    fn an_empty_tree_produces_nothing() {
        let l = build_sunburst("root", 0, |_| Vec::new(), 3, 0.01);
        assert!(l.is_empty());
    }

    #[test]
    fn the_root_covers_the_whole_circle() {
        let l = build_sunburst("root", 1000, |_| Vec::new(), 3, 0.01);
        assert_eq!(l.nodes.len(), 1);
        assert_eq!(l.nodes[0].arc_start, 0.0);
        assert_eq!(l.nodes[0].arc_len, 1.0);
    }

    #[test]
    fn children_split_their_parent_arc_by_size() {
        let l = build_sunburst(
            "root",
            300,
            |p| {
                if p.is_empty() {
                    vec![node("big", 200), node("small", 100)]
                } else {
                    Vec::new()
                }
            },
            2,
            0.0,
        );
        let kids: Vec<&TreeNode> = l.nodes.iter().filter(|n| n.depth == 1).collect();
        assert_eq!(kids.len(), 2);
        let total: f32 = kids.iter().map(|k| k.arc_len).sum();
        assert!((total - 1.0).abs() < 0.001, "arcs summed to {total}");
        // "big" is twice "small".
        let big = kids.iter().find(|k| k.name == "big").unwrap();
        let small = kids.iter().find(|k| k.name == "small").unwrap();
        assert!((big.arc_len / small.arc_len - 2.0).abs() < 0.01);
    }

    #[test]
    fn arcs_do_not_overlap() {
        let l = build_sunburst(
            "root",
            100,
            |p| {
                if p.is_empty() {
                    vec![node("a", 50), node("b", 30), node("c", 20)]
                } else {
                    Vec::new()
                }
            },
            1,
            0.0,
        );
        let mut kids: Vec<&TreeNode> = l.nodes.iter().filter(|n| n.depth == 1).collect();
        kids.sort_by(|a, b| a.arc_start.partial_cmp(&b.arc_start).unwrap());
        for w in kids.windows(2) {
            let end = w[0].arc_start + w[0].arc_len;
            assert!(
                end <= w[1].arc_start + 1e-4,
                "{} overlaps {}",
                w[0].name,
                w[1].name
            );
        }
    }

    #[test]
    fn tiny_children_are_folded_into_other() {
        let l = build_sunburst(
            "root",
            10_000,
            |p| {
                if p.is_empty() {
                    let mut v = vec![node("huge", 9_900)];
                    for i in 0..50 {
                        v.push(node(&format!("tiny{i}"), 2));
                    }
                    v
                } else {
                    Vec::new()
                }
            },
            1,
            0.01,
        );
        let kids: Vec<&TreeNode> = l.nodes.iter().filter(|n| n.depth == 1).collect();
        assert_eq!(kids.len(), 2, "huge + other");
        assert!(kids.iter().any(|k| k.name == "other"));
    }

    #[test]
    fn depth_limit_is_respected() {
        let l = build_sunburst(
            "root",
            100,
            |p| {
                if p.matches('/').count() < 5 {
                    vec![node(&format!("{p}/x"), 100)]
                } else {
                    Vec::new()
                }
            },
            2,
            0.0,
        );
        assert!(l.depth <= 2);
        assert!(l.nodes.iter().all(|n| n.depth <= 2));
    }

    #[test]
    fn squarify_fills_the_square() {
        let rects = squarify(&[50, 30, 20], 1.0, 1.0);
        let area: f32 = rects.iter().map(|r| r[2] * r[3]).sum();
        assert!((area - 1.0).abs() < 0.01, "filled {area} of 1.0");
        for r in &rects {
            assert!(r[2] >= 0.0 && r[3] >= 0.0);
            assert!(r[0] >= -0.001 && r[1] >= -0.001);
        }
    }

    #[test]
    fn squarify_keeps_input_order() {
        let items = [10u64, 90, 50];
        let rects = squarify(&items, 1.0, 1.0);
        // The 90 must have the largest area even though it is second in the input.
        assert_eq!(rects.len(), 3);
        let areas: Vec<f32> = rects.iter().map(|r| r[2] * r[3]).collect();
        assert!(areas[1] > areas[0]);
        assert!(areas[1] > areas[2]);
    }

    #[test]
    fn squarify_handles_degenerate_input() {
        assert_eq!(squarify(&[], 1.0, 1.0).len(), 0);
        let r = squarify(&[0, 0], 1.0, 1.0);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], [0.0; 4]);
    }

    #[test]
    fn treemap_rects_do_not_overlap() {
        let rects = squarify(&[40, 30, 20, 10], 1.0, 1.0);
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let a = rects[i];
                let b = rects[j];
                let overlap_x = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                let overlap_y = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                assert!(
                    overlap_x <= 1e-4 || overlap_y <= 1e-4,
                    "rects {i} and {j} overlap: {a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn top_level_returns_only_ring_zero() {
        let l = build_sunburst(
            "root",
            100,
            |p| {
                if p.is_empty() {
                    vec![node("a", 100)]
                } else {
                    Vec::new()
                }
            },
            2,
            0.0,
        );
        assert_eq!(l.top_level().len(), 1);
    }
}
