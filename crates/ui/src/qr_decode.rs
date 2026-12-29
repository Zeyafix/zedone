#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EccLevel {
    L,
    M,
    Q,
    H,
}

#[derive(Debug, Clone, Copy)]
struct BlockSpec {
    ec_per_block: usize,
    g1_blocks: usize,
    g1_data: usize,
    g2_blocks: usize,
    g2_data: usize,
}

const FORMAT_INFO_TABLE: [(u16, EccLevel, u8); 32] = [
    (0x5412, EccLevel::M, 0),
    (0x5125, EccLevel::M, 1),
    (0x5E7C, EccLevel::M, 2),
    (0x5B4B, EccLevel::M, 3),
    (0x45F9, EccLevel::M, 4),
    (0x40CE, EccLevel::M, 5),
    (0x4F97, EccLevel::M, 6),
    (0x4AA0, EccLevel::M, 7),
    (0x77C4, EccLevel::L, 0),
    (0x72F3, EccLevel::L, 1),
    (0x7DAA, EccLevel::L, 2),
    (0x789D, EccLevel::L, 3),
    (0x662F, EccLevel::L, 4),
    (0x6318, EccLevel::L, 5),
    (0x6C41, EccLevel::L, 6),
    (0x6976, EccLevel::L, 7),
    (0x1689, EccLevel::H, 0),
    (0x13BE, EccLevel::H, 1),
    (0x1CE7, EccLevel::H, 2),
    (0x19D0, EccLevel::H, 3),
    (0x0762, EccLevel::H, 4),
    (0x0255, EccLevel::H, 5),
    (0x0D0C, EccLevel::H, 6),
    (0x083B, EccLevel::H, 7),
    (0x355F, EccLevel::Q, 0),
    (0x3068, EccLevel::Q, 1),
    (0x3F31, EccLevel::Q, 2),
    (0x3A06, EccLevel::Q, 3),
    (0x24B4, EccLevel::Q, 4),
    (0x2183, EccLevel::Q, 5),
    (0x2EDA, EccLevel::Q, 6),
    (0x2BED, EccLevel::Q, 7),
];

fn alignment_centers(version: usize) -> &'static [usize] {
    match version {
        1 => &[],
        2 => &[6, 18],
        3 => &[6, 22],
        4 => &[6, 26],
        5 => &[6, 30],
        6 => &[6, 34],
        7 => &[6, 22, 38],
        8 => &[6, 24, 42],
        9 => &[6, 26, 46],
        10 => &[6, 28, 50],
        11 => &[6, 30, 54],
        12 => &[6, 32, 58],
        13 => &[6, 34, 62],
        14 => &[6, 26, 46, 66],
        15 => &[6, 26, 48, 70],
        16 => &[6, 26, 50, 74],
        17 => &[6, 30, 54, 78],
        18 => &[6, 30, 56, 82],
        19 => &[6, 30, 58, 86],
        20 => &[6, 34, 62, 90],
        _ => &[],
    }
}

fn block_spec(version: usize, ecc: EccLevel) -> Option<BlockSpec> {
    let entry = match (version, ecc) {
        (1, EccLevel::L) => (7, 1, 19, 0, 0),
        (1, EccLevel::M) => (10, 1, 16, 0, 0),
        (1, EccLevel::Q) => (13, 1, 13, 0, 0),
        (1, EccLevel::H) => (17, 1, 9, 0, 0),
        (2, EccLevel::L) => (10, 1, 34, 0, 0),
        (2, EccLevel::M) => (16, 1, 28, 0, 0),
        (2, EccLevel::Q) => (22, 1, 22, 0, 0),
        (2, EccLevel::H) => (28, 1, 16, 0, 0),
        (3, EccLevel::L) => (15, 1, 55, 0, 0),
        (3, EccLevel::M) => (26, 1, 44, 0, 0),
        (3, EccLevel::Q) => (18, 2, 17, 0, 0),
        (3, EccLevel::H) => (22, 2, 13, 0, 0),
        (4, EccLevel::L) => (20, 1, 80, 0, 0),
        (4, EccLevel::M) => (18, 2, 32, 0, 0),
        (4, EccLevel::Q) => (26, 2, 24, 0, 0),
        (4, EccLevel::H) => (16, 4, 9, 0, 0),
        (5, EccLevel::L) => (26, 1, 108, 0, 0),
        (5, EccLevel::M) => (24, 2, 43, 0, 0),
        (5, EccLevel::Q) => (18, 2, 15, 2, 16),
        (5, EccLevel::H) => (22, 2, 11, 2, 12),
        (6, EccLevel::L) => (18, 2, 68, 0, 0),
        (6, EccLevel::M) => (16, 4, 27, 0, 0),
        (6, EccLevel::Q) => (24, 4, 19, 0, 0),
        (6, EccLevel::H) => (28, 4, 15, 0, 0),
        (7, EccLevel::L) => (20, 2, 78, 0, 0),
        (7, EccLevel::M) => (18, 4, 31, 0, 0),
        (7, EccLevel::Q) => (18, 2, 14, 4, 15),
        (7, EccLevel::H) => (26, 4, 13, 1, 14),
        (8, EccLevel::L) => (24, 2, 97, 0, 0),
        (8, EccLevel::M) => (22, 2, 38, 2, 39),
        (8, EccLevel::Q) => (22, 4, 18, 2, 19),
        (8, EccLevel::H) => (26, 4, 14, 2, 15),
        (9, EccLevel::L) => (30, 2, 116, 0, 0),
        (9, EccLevel::M) => (22, 3, 36, 2, 37),
        (9, EccLevel::Q) => (20, 4, 16, 4, 17),
        (9, EccLevel::H) => (24, 4, 12, 4, 13),
        (10, EccLevel::L) => (18, 2, 68, 2, 69),
        (10, EccLevel::M) => (26, 4, 43, 1, 44),
        (10, EccLevel::Q) => (24, 6, 19, 2, 20),
        (10, EccLevel::H) => (28, 6, 15, 2, 16),
        (11, EccLevel::L) => (20, 4, 81, 0, 0),
        (11, EccLevel::M) => (30, 1, 50, 4, 51),
        (11, EccLevel::Q) => (28, 4, 22, 4, 23),
        (11, EccLevel::H) => (24, 3, 12, 8, 13),
        (12, EccLevel::L) => (24, 2, 92, 2, 93),
        (12, EccLevel::M) => (22, 6, 36, 2, 37),
        (12, EccLevel::Q) => (26, 4, 20, 6, 21),
        (12, EccLevel::H) => (28, 7, 14, 4, 15),
        (13, EccLevel::L) => (26, 4, 107, 0, 0),
        (13, EccLevel::M) => (22, 8, 37, 1, 38),
        (13, EccLevel::Q) => (24, 8, 20, 4, 21),
        (13, EccLevel::H) => (22, 12, 11, 4, 12),
        (14, EccLevel::L) => (30, 3, 115, 1, 116),
        (14, EccLevel::M) => (24, 4, 40, 5, 41),
        (14, EccLevel::Q) => (20, 11, 16, 5, 17),
        (14, EccLevel::H) => (24, 11, 12, 5, 13),
        (15, EccLevel::L) => (22, 5, 87, 1, 88),
        (15, EccLevel::M) => (24, 5, 41, 5, 42),
        (15, EccLevel::Q) => (30, 5, 24, 7, 25),
        (15, EccLevel::H) => (24, 11, 12, 7, 13),
        (16, EccLevel::L) => (24, 5, 98, 1, 99),
        (16, EccLevel::M) => (28, 7, 45, 3, 46),
        (16, EccLevel::Q) => (24, 15, 19, 2, 20),
        (16, EccLevel::H) => (30, 3, 15, 13, 16),
        (17, EccLevel::L) => (28, 1, 107, 5, 108),
        (17, EccLevel::M) => (28, 10, 46, 1, 47),
        (17, EccLevel::Q) => (28, 1, 22, 15, 23),
        (17, EccLevel::H) => (28, 2, 14, 17, 15),
        (18, EccLevel::L) => (30, 5, 120, 1, 121),
        (18, EccLevel::M) => (26, 9, 43, 4, 44),
        (18, EccLevel::Q) => (28, 17, 22, 1, 23),
        (18, EccLevel::H) => (28, 2, 14, 19, 15),
        (19, EccLevel::L) => (28, 3, 113, 4, 114),
        (19, EccLevel::M) => (26, 3, 44, 11, 45),
        (19, EccLevel::Q) => (26, 17, 21, 4, 22),
        (19, EccLevel::H) => (26, 9, 13, 16, 14),
        (20, EccLevel::L) => (28, 3, 107, 5, 108),
        (20, EccLevel::M) => (26, 3, 41, 13, 42),
        (20, EccLevel::Q) => (30, 15, 24, 5, 25),
        (20, EccLevel::H) => (28, 15, 15, 10, 16),
        _ => return None,
    };
    Some(BlockSpec {
        ec_per_block: entry.0,
        g1_blocks: entry.1,
        g1_data: entry.2,
        g2_blocks: entry.3,
        g2_data: entry.4,
    })
}

pub fn decode_modules(modules: &[Vec<bool>]) -> Option<String> {
    let dim = modules.len();
    if dim < 21 || !(dim - 17).is_multiple_of(4) || modules.iter().any(|r| r.len() != dim) {
        return None;
    }
    let version = (dim - 17) / 4;
    if !(1..=20).contains(&version) {
        return None;
    }
    let (ecc, mask) = decode_format_info(modules)?;
    let raw = extract_codewords(modules, version, mask);
    let data = correct_and_deinterleave(&raw, version, ecc)?;
    decode_segments(&data, version)
}

pub fn decode_grayscale(luma: &[u8], width: usize, height: usize) -> Option<String> {
    if width < 21 || height < 21 || luma.len() < width.saturating_mul(height) {
        return None;
    }
    let binary = adaptive_binarize(luma, width, height);
    let finders = locate_finders(&binary, width, height);
    if finders.len() < 3 {
        return None;
    }
    let limit = finders.len().min(6);
    for i in 0..limit {
        for j in (i + 1)..limit {
            for k in (j + 1)..limit {
                if let Some(text) =
                    try_decode_triplet(&binary, width, height, [finders[i], finders[j], finders[k]])
                {
                    return Some(text);
                }
            }
        }
    }
    None
}

fn adaptive_binarize(luma: &[u8], width: usize, height: usize) -> Vec<bool> {
    let stride = width + 1;
    let mut integral = vec![0u64; stride * (height + 1)];
    for y in 0..height {
        let mut row_sum = 0u64;
        let row_off = y * width;
        let prev_int = y * stride;
        let cur_int = (y + 1) * stride;
        for x in 0..width {
            row_sum += u64::from(luma[row_off + x]);
            integral[cur_int + x + 1] = integral[prev_int + x + 1] + row_sum;
        }
    }
    let half = (width.min(height) / 10).clamp(8, 36);
    let mut out = vec![false; width * height];
    for y in 0..height {
        let y0 = y.saturating_sub(half);
        let y1 = (y + half + 1).min(height);
        let row_off = y * width;
        for x in 0..width {
            let x0 = x.saturating_sub(half);
            let x1 = (x + half + 1).min(width);
            let area = ((x1 - x0) * (y1 - y0)) as u64;
            let sum = integral[y1 * stride + x1] + integral[y0 * stride + x0]
                - integral[y0 * stride + x1]
                - integral[y1 * stride + x0];
            let pixel = u64::from(luma[row_off + x]);
            out[row_off + x] = pixel * area + 6 * area < sum;
        }
    }
    out
}

#[derive(Clone, Copy)]
struct FinderCandidate {
    x: f64,
    y: f64,
    module_size: f64,
    count: usize,
}

fn check_finder_ratios(counts: &[usize; 5]) -> Option<f64> {
    let total: usize = counts.iter().sum();
    if total < 7 {
        return None;
    }
    let unit = total as f64 / 7.0;
    let tol = unit * 0.55;
    let expected = [unit, unit, 3.0 * unit, unit, unit];
    for (actual, exp) in counts.iter().zip(expected.iter()) {
        if (*actual as f64 - *exp).abs() > tol {
            return None;
        }
    }
    Some(unit)
}

fn verify_vertical(
    binary: &[bool],
    width: usize,
    height: usize,
    cx: usize,
    start_y: usize,
    max_run: usize,
) -> Option<(f64, f64)> {
    let mut counts = [0usize; 5];
    let mut y = start_y as isize;
    while y >= 0 && binary[y as usize * width + cx] && counts[2] <= max_run {
        counts[2] += 1;
        y -= 1;
    }
    if y < 0 || counts[2] > max_run {
        return None;
    }
    while y >= 0 && !binary[y as usize * width + cx] && counts[1] <= max_run {
        counts[1] += 1;
        y -= 1;
    }
    if y < 0 || counts[1] == 0 {
        return None;
    }
    while y >= 0 && binary[y as usize * width + cx] && counts[0] <= max_run {
        counts[0] += 1;
        y -= 1;
    }
    if counts[0] == 0 {
        return None;
    }
    let mut y2 = start_y + 1;
    while y2 < height && binary[y2 * width + cx] && counts[2] <= max_run {
        counts[2] += 1;
        y2 += 1;
    }
    if y2 >= height || counts[2] > max_run {
        return None;
    }
    while y2 < height && !binary[y2 * width + cx] && counts[3] <= max_run {
        counts[3] += 1;
        y2 += 1;
    }
    if y2 >= height || counts[3] == 0 {
        return None;
    }
    while y2 < height && binary[y2 * width + cx] && counts[4] <= max_run {
        counts[4] += 1;
        y2 += 1;
    }
    if counts[4] == 0 {
        return None;
    }
    let unit = check_finder_ratios(&counts)?;
    let center_y = y2 as f64 - counts[4] as f64 - counts[3] as f64 - counts[2] as f64 * 0.5;
    Some((center_y, unit))
}

fn verify_horizontal(
    binary: &[bool],
    width: usize,
    cx: usize,
    cy: usize,
    max_run: usize,
) -> Option<(f64, f64)> {
    let row = &binary[cy * width..(cy + 1) * width];
    let mut counts = [0usize; 5];
    let mut x = cx as isize;
    while x >= 0 && row[x as usize] && counts[2] <= max_run {
        counts[2] += 1;
        x -= 1;
    }
    if x < 0 || counts[2] > max_run {
        return None;
    }
    while x >= 0 && !row[x as usize] && counts[1] <= max_run {
        counts[1] += 1;
        x -= 1;
    }
    if x < 0 || counts[1] == 0 {
        return None;
    }
    while x >= 0 && row[x as usize] && counts[0] <= max_run {
        counts[0] += 1;
        x -= 1;
    }
    if counts[0] == 0 {
        return None;
    }
    let mut x2 = cx + 1;
    while x2 < width && row[x2] && counts[2] <= max_run {
        counts[2] += 1;
        x2 += 1;
    }
    if x2 >= width || counts[2] > max_run {
        return None;
    }
    while x2 < width && !row[x2] && counts[3] <= max_run {
        counts[3] += 1;
        x2 += 1;
    }
    if x2 >= width || counts[3] == 0 {
        return None;
    }
    while x2 < width && row[x2] && counts[4] <= max_run {
        counts[4] += 1;
        x2 += 1;
    }
    if counts[4] == 0 {
        return None;
    }
    let unit = check_finder_ratios(&counts)?;
    let center_x = x2 as f64 - counts[4] as f64 - counts[3] as f64 - counts[2] as f64 * 0.5;
    Some((center_x, unit))
}

fn locate_finders(binary: &[bool], width: usize, height: usize) -> Vec<FinderCandidate> {
    let mut candidates: Vec<FinderCandidate> = Vec::new();
    let step = (height / 180).clamp(1, 3);
    let mut y = step / 2;
    while y < height {
        let row = &binary[y * width..(y + 1) * width];
        let mut counts = [0usize; 5];
        let mut state = 0usize;
        for (x, &dark) in row.iter().enumerate() {
            if dark {
                if !state.is_multiple_of(2) {
                    state += 1;
                }
                counts[state] += 1;
            } else if state.is_multiple_of(2) {
                if state == 4 {
                    if let Some(unit) = check_finder_ratios(&counts) {
                        let est_x =
                            x as f64 - counts[4] as f64 - counts[3] as f64 - counts[2] as f64 * 0.5;
                        let cx = (est_x.round() as isize).clamp(0, width as isize - 1) as usize;
                        let max_run = (counts[2] * 2).max(12);
                        if let Some((cy, v_unit)) =
                            verify_vertical(binary, width, height, cx, y, max_run)
                        {
                            let cy_u = (cy.round() as isize).clamp(0, height as isize - 1) as usize;
                            if let Some((rx, h_unit)) =
                                verify_horizontal(binary, width, cx, cy_u, max_run)
                            {
                                let avg_unit = (unit + v_unit + h_unit) / 3.0;
                                merge_candidate(&mut candidates, rx, cy, avg_unit);
                            }
                        }
                    }
                    counts[0] = counts[2];
                    counts[1] = counts[3];
                    counts[2] = counts[4];
                    counts[3] = 1;
                    counts[4] = 0;
                    state = 3;
                } else {
                    state += 1;
                    counts[state] += 1;
                }
            } else {
                counts[state] += 1;
            }
        }
        if state == 4
            && let Some(unit) = check_finder_ratios(&counts)
        {
            let est_x = width as f64 - counts[4] as f64 - counts[3] as f64 - counts[2] as f64 * 0.5;
            let cx = (est_x.round() as isize).clamp(0, width as isize - 1) as usize;
            let max_run = (counts[2] * 2).max(12);
            if let Some((cy, v_unit)) = verify_vertical(binary, width, height, cx, y, max_run) {
                let cy_u = (cy.round() as isize).clamp(0, height as isize - 1) as usize;
                if let Some((rx, h_unit)) = verify_horizontal(binary, width, cx, cy_u, max_run) {
                    let avg_unit = (unit + v_unit + h_unit) / 3.0;
                    merge_candidate(&mut candidates, rx, cy, avg_unit);
                }
            }
        }
        y += step;
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.count));
    candidates
}

fn merge_candidate(candidates: &mut Vec<FinderCandidate>, x: f64, y: f64, unit: f64) {
    for c in candidates.iter_mut() {
        let limit = c.module_size.max(unit) * 1.6;
        if (c.x - x).abs() <= limit
            && (c.y - y).abs() <= limit
            && (c.module_size - unit).abs() <= c.module_size.max(unit) * 0.5
        {
            let n = c.count as f64;
            c.x = (c.x * n + x) / (n + 1.0);
            c.y = (c.y * n + y) / (n + 1.0);
            c.module_size = (c.module_size * n + unit) / (n + 1.0);
            c.count += 1;
            return;
        }
    }
    candidates.push(FinderCandidate {
        x,
        y,
        module_size: unit,
        count: 1,
    });
}

fn dist(a: FinderCandidate, b: FinderCandidate) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn try_decode_triplet(
    binary: &[bool],
    width: usize,
    height: usize,
    pts: [FinderCandidate; 3],
) -> Option<String> {
    let d01 = dist(pts[0], pts[1]);
    let d12 = dist(pts[1], pts[2]);
    let d02 = dist(pts[0], pts[2]);
    let (tl, mut p1, mut p2) = if d12 >= d01 && d12 >= d02 {
        (pts[0], pts[1], pts[2])
    } else if d02 >= d01 && d02 >= d12 {
        (pts[1], pts[0], pts[2])
    } else {
        (pts[2], pts[0], pts[1])
    };
    let cross = (p1.x - tl.x) * (p2.y - tl.y) - (p1.y - tl.y) * (p2.x - tl.x);
    if cross < 0.0 {
        std::mem::swap(&mut p1, &mut p2);
    }
    let tr = p1;
    let bl = p2;
    let avg_unit = (tl.module_size + tr.module_size + bl.module_size) / 3.0;
    if avg_unit < 0.8 {
        return None;
    }
    let side_px = (dist(tl, tr) + dist(tl, bl)) * 0.5;
    let est_dim = (side_px / avg_unit).round() as isize + 7;
    let base_version = ((est_dim - 17 + 2) / 4).clamp(1, 20);
    for delta in [0isize, -1, 1] {
        let v = base_version + delta;
        if !(1..=20).contains(&v) {
            continue;
        }
        let dim = (4 * v + 17) as usize;
        let span = (dim - 7) as f64;
        let ux_x = (tr.x - tl.x) / span;
        let ux_y = (tr.y - tl.y) / span;
        let uy_x = (bl.x - tl.x) / span;
        let uy_y = (bl.y - tl.y) / span;
        let mut grid = vec![vec![false; dim]; dim];
        for (row, grid_row) in grid.iter_mut().enumerate() {
            let dy = row as f64 - 3.0;
            for (col, cell) in grid_row.iter_mut().enumerate() {
                let dx = col as f64 - 3.0;
                let px = (tl.x + dx * ux_x + dy * uy_x).round() as isize;
                let py = (tl.y + dx * ux_y + dy * uy_y).round() as isize;
                if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                    *cell = binary[py as usize * width + px as usize];
                }
            }
        }
        if let Some(decoded) = decode_modules(&grid) {
            return Some(decoded);
        }
    }
    None
}

fn decode_format_info(modules: &[Vec<bool>]) -> Option<(EccLevel, u8)> {
    let dim = modules.len();
    let mut f1 = 0u16;
    for &(r, c) in &[
        (8, 0),
        (8, 1),
        (8, 2),
        (8, 3),
        (8, 4),
        (8, 5),
        (8, 7),
        (8, 8),
        (7, 8),
        (5, 8),
        (4, 8),
        (3, 8),
        (2, 8),
        (1, 8),
        (0, 8),
    ] {
        f1 = (f1 << 1) | u16::from(modules[r][c]);
    }
    let mut f2 = 0u16;
    for i in 0..7 {
        f2 = (f2 << 1) | u16::from(modules[dim - 1 - i][8]);
    }
    for i in 0..8 {
        f2 = (f2 << 1) | u16::from(modules[8][dim - 8 + i]);
    }
    let mut best: Option<(u32, EccLevel, u8)> = None;
    for &(code, ecc, mask) in &FORMAT_INFO_TABLE {
        let d1 = (f1 ^ code).count_ones();
        let d2 = (f2 ^ code).count_ones();
        let d = d1.min(d2);
        if d <= 3 && best.is_none_or(|(bd, _, _)| d < bd) {
            best = Some((d, ecc, mask));
        }
    }
    best.map(|(_, ecc, mask)| (ecc, mask))
}

fn is_masked(mask: u8, row: usize, col: usize) -> bool {
    match mask {
        0 => (row + col).is_multiple_of(2),
        1 => row.is_multiple_of(2),
        2 => col.is_multiple_of(3),
        3 => (row + col).is_multiple_of(3),
        4 => ((row / 2) + (col / 3)).is_multiple_of(2),
        5 => (row * col).is_multiple_of(2) && (row * col).is_multiple_of(3),
        6 => ((row * col) % 2 + (row * col) % 3).is_multiple_of(2),
        7 => ((row + col) % 2 + (row * col) % 3).is_multiple_of(2),
        _ => false,
    }
}

fn build_function_mask(dim: usize, version: usize) -> Vec<Vec<bool>> {
    let mut func = vec![vec![false; dim]; dim];
    let mark = |f: &mut Vec<Vec<bool>>, r0: usize, c0: usize, h: usize, w: usize| {
        for row in f.iter_mut().take((r0 + h).min(dim)).skip(r0) {
            for cell in row.iter_mut().take((c0 + w).min(dim)).skip(c0) {
                *cell = true;
            }
        }
    };
    mark(&mut func, 0, 0, 9, 9);
    mark(&mut func, 0, dim - 8, 9, 8);
    mark(&mut func, dim - 8, 0, 8, 9);
    for cell in func[6].iter_mut().take(dim) {
        *cell = true;
    }
    for row in func.iter_mut().take(dim) {
        row[6] = true;
    }
    let centers = alignment_centers(version);
    for &r in centers {
        for &c in centers {
            let overlaps_finder =
                (r <= 8 && c <= 8) || (r <= 8 && c >= dim - 9) || (r >= dim - 9 && c <= 8);
            if !overlaps_finder {
                mark(&mut func, r - 2, c - 2, 5, 5);
            }
        }
    }
    if version >= 7 {
        mark(&mut func, 0, dim - 11, 6, 3);
        mark(&mut func, dim - 11, 0, 3, 6);
    }
    func
}

fn extract_codewords(modules: &[Vec<bool>], version: usize, mask: u8) -> Vec<u8> {
    let dim = modules.len();
    let func = build_function_mask(dim, version);
    let mut out = Vec::new();
    let mut current = 0u8;
    let mut bits = 0u8;
    let mut upward = true;
    let mut col = dim as isize - 1;
    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..dim {
            let row = if upward { dim - 1 - step } else { step };
            for dx in 0..2 {
                let c = (col - dx) as usize;
                if func[row][c] {
                    continue;
                }
                let bit = modules[row][c] ^ is_masked(mask, row, c);
                current = (current << 1) | u8::from(bit);
                bits += 1;
                if bits == 8 {
                    out.push(current);
                    current = 0;
                    bits = 0;
                }
            }
        }
        upward = !upward;
        col -= 2;
    }
    out
}

fn gf_tables() -> ([u8; 512], [u8; 256]) {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x = 1u16;
    for (i, slot) in exp.iter_mut().enumerate().take(255) {
        *slot = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11d;
        }
    }
    for i in 255..512 {
        exp[i] = exp[i - 255];
    }
    (exp, log)
}

fn gf_mul(a: u8, b: u8, exp: &[u8; 512], log: &[u8; 256]) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        exp[usize::from(log[usize::from(a)]) + usize::from(log[usize::from(b)])]
    }
}

fn gf_inv(a: u8, exp: &[u8; 512], log: &[u8; 256]) -> u8 {
    exp[255 - usize::from(log[usize::from(a)])]
}

fn rs_correct_block(block: &mut [u8], ec_len: usize) -> bool {
    let (exp, log) = gf_tables();
    let n = block.len();
    let mut syndromes = vec![0u8; ec_len];
    let mut has_error = false;
    for (i, slot) in syndromes.iter_mut().enumerate() {
        let mut s = 0u8;
        let root = exp[i];
        for &byte in block.iter() {
            s = gf_mul(s, root, &exp, &log) ^ byte;
        }
        *slot = s;
        if s != 0 {
            has_error = true;
        }
    }
    if !has_error {
        return true;
    }

    let mut sigma = vec![1u8];
    let mut prev_sigma = vec![1u8];
    let mut l = 0usize;
    let mut m = 1usize;
    let mut b_val = 1u8;

    for r in 0..ec_len {
        let mut d = syndromes[r];
        for i in 1..=l {
            if i < sigma.len() {
                d ^= gf_mul(sigma[i], syndromes[r - i], &exp, &log);
            }
        }
        if d == 0 {
            m += 1;
        } else {
            let t = sigma.clone();
            let scale = gf_mul(d, gf_inv(b_val, &exp, &log), &exp, &log);
            let needed = prev_sigma.len() + m;
            if sigma.len() < needed {
                sigma.resize(needed, 0);
            }
            for (idx, &coeff) in prev_sigma.iter().enumerate() {
                sigma[idx + m] ^= gf_mul(scale, coeff, &exp, &log);
            }
            if 2 * l <= r {
                l = r + 1 - l;
                prev_sigma = t;
                b_val = d;
                m = 1;
            } else {
                m += 1;
            }
        }
    }

    while sigma.len() > 1 && sigma.last() == Some(&0) {
        sigma.pop();
    }
    let num_errors = sigma.len().saturating_sub(1);
    if num_errors == 0 || num_errors * 2 > ec_len {
        return false;
    }

    let mut omega = vec![0u8; ec_len];
    for i in 0..ec_len {
        let mut sum = 0u8;
        for (j, &s_coeff) in sigma.iter().enumerate() {
            if j <= i {
                sum ^= gf_mul(s_coeff, syndromes[i - j], &exp, &log);
            }
        }
        omega[i] = sum;
    }

    let mut positions = Vec::with_capacity(num_errors);
    for i in 0..n {
        let x_inv = exp[(255 - (i % 255)) % 255];
        let mut val = 0u8;
        let mut x_pow = 1u8;
        for &coeff in &sigma {
            val ^= gf_mul(coeff, x_pow, &exp, &log);
            x_pow = gf_mul(x_pow, x_inv, &exp, &log);
        }
        if val == 0 {
            positions.push((n - 1 - i, x_inv));
        }
    }
    if positions.len() != num_errors {
        return false;
    }

    for &(pos, x_inv) in &positions {
        let mut num = 0u8;
        let mut x_pow = 1u8;
        for &coeff in omega.iter().take(num_errors) {
            num ^= gf_mul(coeff, x_pow, &exp, &log);
            x_pow = gf_mul(x_pow, x_inv, &exp, &log);
        }
        let mut den = 0u8;
        let mut x_pow_even = 1u8;
        let x_inv_sq = gf_mul(x_inv, x_inv, &exp, &log);
        let mut j = 1usize;
        while j < sigma.len() {
            den ^= gf_mul(sigma[j], x_pow_even, &exp, &log);
            x_pow_even = gf_mul(x_pow_even, x_inv_sq, &exp, &log);
            j += 2;
        }
        let den = gf_mul(den, x_inv, &exp, &log);
        if den == 0 {
            return false;
        }
        let err_mag = gf_mul(num, gf_inv(den, &exp, &log), &exp, &log);
        block[pos] ^= err_mag;
    }

    for i in 0..ec_len {
        let mut s = 0u8;
        let root = exp[i];
        for &byte in block.iter() {
            s = gf_mul(s, root, &exp, &log) ^ byte;
        }
        if s != 0 {
            return false;
        }
    }
    true
}

fn correct_and_deinterleave(raw: &[u8], version: usize, ecc: EccLevel) -> Option<Vec<u8>> {
    let spec = block_spec(version, ecc)?;
    let total_blocks = spec.g1_blocks + spec.g2_blocks;
    let total_data = spec.g1_blocks * spec.g1_data + spec.g2_blocks * spec.g2_data;
    let total_ec = total_blocks * spec.ec_per_block;
    if raw.len() < total_data + total_ec {
        return None;
    }

    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(total_blocks);
    for i in 0..total_blocks {
        let data_len = if i < spec.g1_blocks {
            spec.g1_data
        } else {
            spec.g2_data
        };
        blocks.push(Vec::with_capacity(data_len + spec.ec_per_block));
    }

    let max_data = spec.g1_data.max(spec.g2_data);
    let mut cursor = 0usize;
    for col in 0..max_data {
        for (b_idx, block) in blocks.iter_mut().enumerate() {
            let data_len = if b_idx < spec.g1_blocks {
                spec.g1_data
            } else {
                spec.g2_data
            };
            if col < data_len {
                block.push(raw[cursor]);
                cursor += 1;
            }
        }
    }
    for _ in 0..spec.ec_per_block {
        for block in &mut blocks {
            block.push(raw[cursor]);
            cursor += 1;
        }
    }

    let mut result = Vec::with_capacity(total_data);
    for (b_idx, block) in blocks.iter_mut().enumerate() {
        if !rs_correct_block(block, spec.ec_per_block) {
            return None;
        }
        let data_len = if b_idx < spec.g1_blocks {
            spec.g1_data
        } else {
            spec.g2_data
        };
        result.extend_from_slice(&block[..data_len]);
    }
    Some(result)
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len() * 8 - self.bit_pos
    }

    fn read(&mut self, count: usize) -> Option<usize> {
        if count > self.remaining() {
            return None;
        }
        let mut val = 0usize;
        for _ in 0..count {
            let byte = self.data[self.bit_pos / 8];
            let bit = (byte >> (7 - (self.bit_pos % 8))) & 1;
            val = (val << 1) | usize::from(bit);
            self.bit_pos += 1;
        }
        Some(val)
    }
}

const ALPHANUMERIC: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

fn decode_segments(data: &[u8], version: usize) -> Option<String> {
    let mut reader = BitReader::new(data);
    let mut bytes = Vec::new();
    while reader.remaining() >= 4 {
        let mode = reader.read(4)?;
        match mode {
            0b0000 => break,
            0b0111 => {
                let first = reader.read(8)?;
                if first & 0x80 != 0 {
                    let _ = reader.read(8)?;
                    if first & 0x40 != 0 {
                        let _ = reader.read(8)?;
                    }
                }
            }
            0b0100 => {
                let count_bits = if version <= 9 { 8 } else { 16 };
                let len = reader.read(count_bits)?;
                for _ in 0..len {
                    bytes.push(reader.read(8)? as u8);
                }
            }
            0b0010 => {
                let count_bits = if version <= 9 { 9 } else { 11 };
                let mut len = reader.read(count_bits)?;
                while len >= 2 {
                    let pair = reader.read(11)?;
                    bytes.push(ALPHANUMERIC[(pair / 45).min(44)]);
                    bytes.push(ALPHANUMERIC[pair % 45]);
                    len -= 2;
                }
                if len == 1 {
                    let single = reader.read(6)?;
                    bytes.push(ALPHANUMERIC[single.min(44)]);
                }
            }
            0b0001 => {
                let count_bits = if version <= 9 { 10 } else { 12 };
                let mut len = reader.read(count_bits)?;
                while len >= 3 {
                    let v = reader.read(10)?;
                    bytes.extend_from_slice(format!("{v:03}").as_bytes());
                    len -= 3;
                }
                if len == 2 {
                    let v = reader.read(7)?;
                    bytes.extend_from_slice(format!("{v:02}").as_bytes());
                } else if len == 1 {
                    let v = reader.read(4)?;
                    bytes.extend_from_slice(format!("{v}").as_bytes());
                }
            }
            _ => return None,
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_grayscale(modules: &[Vec<bool>], scale: usize, quiet: usize) -> (Vec<u8>, usize) {
        let dim = modules.len();
        let size = (dim + quiet * 2) * scale;
        let mut luma = vec![240u8; size * size];
        for (r, row) in modules.iter().enumerate() {
            for (c, &dark) in row.iter().enumerate() {
                let val = if dark { 20u8 } else { 240u8 };
                for dy in 0..scale {
                    for dx in 0..scale {
                        let y = (r + quiet) * scale + dy;
                        let x = (c + quiet) * scale + dx;
                        luma[y * size + x] = val;
                    }
                }
            }
        }
        (luma, size)
    }

    fn rotate_90(luma: &[u8], size: usize) -> Vec<u8> {
        let mut out = vec![0u8; size * size];
        for y in 0..size {
            for x in 0..size {
                out[x * size + (size - 1 - y)] = luma[y * size + x];
            }
        }
        out
    }

    #[test]
    fn decodes_zedone_encoded_qr_across_utf8_rotations_and_noise() {
        for payload in [
            "zedone://invite/127.0.0.1:41731/0123456789abcdef0123456789abcdef",
            " exact QR café 😀 Привет мир ",
            &"A".repeat(180),
        ] {
            let modules = zedone_core::qr::encode(payload).expect("encode");
            assert_eq!(decode_modules(&modules).as_deref(), Some(payload));

            let (mut luma, size) = render_grayscale(&modules, 6, 4);
            for _ in 0..4 {
                assert_eq!(
                    decode_grayscale(&luma, size, size).as_deref(),
                    Some(payload)
                );
                luma = rotate_90(&luma, size);
            }

            let mut damaged = modules.clone();
            let mid = damaged.len() / 2;
            damaged[mid][mid] = !damaged[mid][mid];
            damaged[mid][mid + 1] = !damaged[mid][mid + 1];
            assert_eq!(decode_modules(&damaged).as_deref(), Some(payload));
        }

        let blank = vec![240u8; 160 * 160];
        assert_eq!(decode_grayscale(&blank, 160, 160), None);
    }
}
