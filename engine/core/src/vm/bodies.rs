//! Exact release body membership (LLP 1172.008.002 D1).
use alloc::{collections::BTreeSet, vec, vec::Vec};

const BLOCK_WIRES: usize = 16;
const MAX_DICT: usize = 65_536;
const MAX_DIST: usize = 65_536;
const HASH_BUCKETS: usize = 32_768;
const COMPRESSED_KEY: u32 = u32::MAX;
const FLAG_REV: u8 = 1;

fn offset(data: &[u8]) -> Result<u32, &'static str> {
    u32::try_from(data.len()).map_err(|_| "linked body index exceeds 4 GiB")
}

#[inline(always)]
fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn number(bytes: &mut &[u8]) -> usize {
    u32::from_le_bytes(bytes.split_off(..4).unwrap().try_into().unwrap()) as usize
}

fn put_varint(out: &mut Vec<u8>, mut n: usize) {
    while n >= 0x80 {
        out.push((n as u8 & 0x7f) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

#[inline(always)]
fn get_varint(bytes: &mut &[u8]) -> usize {
    let b = bytes[0];
    *bytes = &bytes[1..];
    if b < 0x80 {
        return b as usize;
    }
    let mut val = (b & 0x7f) as usize;
    let mut shift = 7u32;
    loop {
        let b = bytes[0];
        *bytes = &bytes[1..];
        val |= ((b & 0x7f) as usize) << shift;
        if b < 0x80 {
            return val;
        }
        shift += 7;
    }
}

/// Encode distinct release bodies for exact byte-for-byte membership checks.
///
/// Short single-wire groups and narrow-span equal-length groups keep direct
/// slice lookup. All wider groups share one sorted, front-and-suffix coded
/// block index compressed with a byte-aligned shared-dictionary LZ77 stream.
pub fn encode(bodies: &BTreeSet<&[u8]>) -> Result<(Vec<[u32; 2]>, Vec<u8>), &'static str> {
    let mut sorted: Vec<_> = bodies.iter().copied().collect();
    sorted.sort_by_key(|w| w.len());
    let mut directory = Vec::new();
    let mut data = Vec::new();
    let mut wide: Vec<&[u8]> = Vec::new();

    for group in sorted.chunk_by(|a, b| a.len() == b.len()) {
        let first = group[0];
        if group.len() == 1 {
            if first.len() <= 24 {
                directory.push([offset(first)?, offset(&data)?]);
                data.extend_from_slice(first);
            } else {
                wide.push(first);
            }
            continue;
        }
        let mut lo = first.len();
        let mut hi = 0;
        for wire in &group[1..] {
            let mut pairs = first.iter().zip(*wire);
            lo = lo.min(pairs.position(|(a, b)| a != b).unwrap());
            hi = hi.max(first.iter().zip(*wire).rposition(|(a, b)| a != b).unwrap() + 1);
            if hi - lo > 16 {
                break;
            }
        }
        if hi - lo <= 16 && (first.len() <= 64 || group.len() >= 8) {
            directory.push([offset(first)?, offset(&data)?]);
            data.extend_from_slice(&(lo as u32).to_le_bytes());
            data.extend_from_slice(&(hi as u32).to_le_bytes());
            data.extend_from_slice(&first[..lo]);
            data.extend_from_slice(&first[hi..]);
            for wire in group {
                data.extend_from_slice(&wire[lo..hi]);
            }
        } else {
            wide.extend_from_slice(group);
        }
    }

    if !wide.is_empty() {
        let at = offset(&data)?;
        encode_compressed(&wide, &mut data)?;
        directory.push([COMPRESSED_KEY, at]);
    }
    offset(&data)?;
    Ok((directory, data))
}

fn front_suffix_len(wires: &[Vec<u8>]) -> usize {
    let mut total = 0usize;
    for chunk in wires.chunks(BLOCK_WIRES) {
        total += chunk[0].len() + 2;
        for pair in chunk.windows(2) {
            let (prev, cur) = (&pair[0], &pair[1]);
            let lcp = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
            let max_lcs = (prev.len() - lcp).min(cur.len() - lcp);
            let lcs = prev[prev.len() - max_lcs..]
                .iter()
                .rev()
                .zip(cur[cur.len() - max_lcs..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            total += 3 + (cur.len() - lcp - lcs);
        }
    }
    total
}

fn encode_front_suffix_block(chunk: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    put_varint(&mut out, chunk[0].len());
    out.extend_from_slice(&chunk[0]);
    for pair in chunk.windows(2) {
        let (prev, cur) = (&pair[0], &pair[1]);
        let lcp = prev.iter().zip(cur).take_while(|(a, b)| a == b).count();
        let max_lcs = (prev.len() - lcp).min(cur.len() - lcp);
        let lcs = prev[prev.len() - max_lcs..]
            .iter()
            .rev()
            .zip(cur[cur.len() - max_lcs..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let mid_len = cur.len() - lcp - lcs;
        put_varint(&mut out, lcp);
        put_varint(&mut out, lcs);
        put_varint(&mut out, mid_len);
        out.extend_from_slice(&cur[lcp..lcp + mid_len]);
    }
    out
}

fn build_template_dict(ordered: &[Vec<u8>], raw_total: usize) -> Vec<u8> {
    if ordered.len() < 128 || raw_total < 16_384 {
        return Vec::new();
    }
    let budget = MAX_DICT.min(raw_total / 4);
    let mut seen: BTreeSet<&[u8]> = BTreeSet::new();
    let mut dict = Vec::with_capacity(budget);
    let nb = ordered.len().div_ceil(BLOCK_WIRES);
    let step = (nb / 800).max(1);
    for b in (0..nb).step_by(step) {
        let w = &ordered[b * BLOCK_WIRES];
        if w.len() < 16 || w.len() > 2048 {
            continue;
        }
        let start = w.len() / 4;
        let sig = &w[start..(start + 16).min(w.len())];
        if seen.insert(sig) {
            if dict.len() + w.len() > budget {
                break;
            }
            dict.extend_from_slice(w);
        }
    }
    dict
}

#[inline(always)]
fn hash3(b: &[u8]) -> usize {
    let v = (b[0] as u32) | ((b[1] as u32) << 8) | ((b[2] as u32) << 16);
    (v.wrapping_mul(0x1e35_a7bd) >> 17) as usize
}

// Byte-aligned LZ77 token byte `t`:
//   0x00..=0x3F: literal run of `(t + 1)` bytes (`1..=64`)
//   0x40..=0x5F: zero run of `((t & 0x1F) + 2)` bytes (`2..=33`)
//   0x60..=0x7F: repeat last match distance, len `((t & 0x1F) + 3)` (`3..=34`)
//   0x80..=0xBF: short match dist `1..=256` (1B `d - 1`), len `((t & 0x3F) + 3)` (`3..=66`)
//   0xC0..=0xFE: long match dist `1..=65536` (2B LE `d - 1`), len `((t & 0x3F) + 4)` (`4..=66`)
//   0xFF: extra-long match: next byte `ex` -> len `67 + ex` (`67..=322`), 2B LE `d - 1`
fn lz_encode(src: &[u8], dict: &[u8], dict_head: &[u32], dict_prev: &[u32], out: &mut Vec<u8>) {
    put_varint(out, src.len());
    let base = dict.len();
    let mut buf = Vec::with_capacity(base + src.len());
    buf.extend_from_slice(dict);
    buf.extend_from_slice(src);
    let n = buf.len();
    let mut head = dict_head.to_vec();
    let mut prev = Vec::with_capacity(n);
    prev.extend_from_slice(dict_prev);
    prev.resize(n, u32::MAX);

    let mut lit_start = base;
    let mut last_dist = 0usize;
    let mut i = base;
    let flush_lits = |out: &mut Vec<u8>, lits: &[u8]| {
        for chunk in lits.chunks(64) {
            out.push((chunk.len() - 1) as u8);
            out.extend_from_slice(chunk);
        }
    };
    while i < n {
        let mut zlen = 0;
        while i + zlen < n && buf[i + zlen] == 0 && zlen < 33 {
            zlen += 1;
        }
        let mut best_len = 0usize;
        let mut best_dist = 0usize;
        let mut best_saving = 0isize;
        if last_dist > 0 && i >= last_dist {
            let p = i - last_dist;
            let lim = (n - i).min(34);
            let mut ml = 0;
            while ml < lim && buf[p + ml] == buf[i + ml] {
                ml += 1;
            }
            if ml >= 3 {
                best_len = ml;
                best_dist = last_dist;
                best_saving = ml as isize - 1;
            }
        }
        if i + 3 <= n {
            let h = hash3(&buf[i..i + 3]);
            let mut pos = head[h];
            let mut tries = 0usize;
            while pos != u32::MAX && tries < 12 {
                let p = pos as usize;
                let dist = i - p;
                if dist > MAX_DIST {
                    break;
                }
                if buf[p] == buf[i] && buf[p + 1] == buf[i + 1] && buf[p + 2] == buf[i + 2] {
                    let lim = (n - i).min(322);
                    let mut ml = 3;
                    while ml < lim && buf[p + ml] == buf[i + ml] {
                        ml += 1;
                    }
                    let cost = if dist == last_dist && ml <= 34 {
                        1isize
                    } else if dist <= 256 && ml <= 66 {
                        2isize
                    } else if ml >= 4 && ml < 67 {
                        3isize
                    } else if ml >= 67 {
                        4isize
                    } else {
                        999isize
                    };
                    let saving = ml as isize - cost;
                    if saving > best_saving {
                        best_saving = saving;
                        best_len = ml;
                        best_dist = dist;
                    }
                }
                pos = prev[p];
                tries += 1;
            }
            prev[i] = head[h];
            head[h] = i as u32;
        }
        let z_saving = if zlen >= 2 { zlen as isize - 1 } else { 0 };
        let lit_penalty = if i > lit_start { 1isize } else { 0 };
        if z_saving >= best_saving && z_saving > lit_penalty {
            if i > lit_start {
                flush_lits(out, &buf[lit_start..i]);
            }
            out.push(0x40 | ((zlen - 2) as u8));
            for k in 1..zlen {
                if i + k + 3 <= n {
                    let h = hash3(&buf[i + k..i + k + 3]);
                    prev[i + k] = head[h];
                    head[h] = (i + k) as u32;
                }
            }
            i += zlen;
            lit_start = i;
        } else if best_saving > lit_penalty {
            if i > lit_start {
                flush_lits(out, &buf[lit_start..i]);
            }
            if best_dist == last_dist && best_len <= 34 {
                out.push(0x60 | ((best_len - 3) as u8));
            } else if best_dist <= 256 && best_len <= 66 {
                out.push(0x80 | ((best_len - 3) as u8));
                out.push((best_dist - 1) as u8);
            } else {
                let d = (best_dist - 1) as u16;
                if best_len < 67 {
                    out.push(0xc0 | ((best_len - 4) as u8));
                } else {
                    out.push(0xff);
                    out.push((best_len - 67) as u8);
                }
                out.extend_from_slice(&d.to_le_bytes());
            }
            last_dist = best_dist;
            for k in 1..best_len {
                if i + k + 3 <= n {
                    let h = hash3(&buf[i + k..i + k + 3]);
                    prev[i + k] = head[h];
                    head[h] = (i + k) as u32;
                }
            }
            i += best_len;
            lit_start = i;
        } else {
            i += 1;
        }
    }
    if n > lit_start {
        flush_lits(out, &buf[lit_start..n]);
    }
}

fn encode_compressed(wires: &[&[u8]], data: &mut Vec<u8>) -> Result<(), &'static str> {
    let mut fwd: Vec<Vec<u8>> = wires.iter().map(|w| w.to_vec()).collect();
    fwd.sort();
    let mut rev_wires: Vec<Vec<u8>> = wires
        .iter()
        .map(|w| w.iter().copied().rev().collect())
        .collect();
    rev_wires.sort();
    let use_rev = front_suffix_len(&rev_wires) < front_suffix_len(&fwd);
    let ordered = if use_rev { rev_wires } else { fwd };

    let raw_blocks: Vec<Vec<u8>> = ordered
        .chunks(BLOCK_WIRES)
        .map(encode_front_suffix_block)
        .collect();
    let raw_total: usize = raw_blocks.iter().map(Vec::len).sum();
    let dict = build_template_dict(&ordered, raw_total);

    let num_blocks = raw_blocks.len();
    let mut sep_bytes = Vec::new();
    let mut sep_offsets = Vec::with_capacity(num_blocks);
    sep_offsets.push(0u32);
    for b in 1..num_blocks {
        let prev_last = &ordered[b * BLOCK_WIRES - 1];
        let cur_first = &ordered[b * BLOCK_WIRES];
        let lcp = prev_last
            .iter()
            .zip(cur_first)
            .take_while(|(x, y)| x == y)
            .count();
        let sep_len = (lcp + 1).min(cur_first.len());
        sep_bytes.extend_from_slice(&cur_first[..sep_len]);
        sep_offsets.push(offset(&sep_bytes)?);
    }

    let mut dict_head = vec![u32::MAX; HASH_BUCKETS];
    let mut dict_prev = vec![u32::MAX; dict.len()];
    if dict.len() >= 3 {
        for i in 0..=dict.len() - 3 {
            let h = hash3(&dict[i..i + 3]);
            dict_prev[i] = dict_head[h];
            dict_head[h] = i as u32;
        }
    }

    let mut block_payloads = Vec::new();
    let mut block_offsets = Vec::with_capacity(num_blocks + 1);
    block_offsets.push(0u32);
    for blk in &raw_blocks {
        lz_encode(blk, &dict, &dict_head, &dict_prev, &mut block_payloads);
        block_offsets.push(offset(&block_payloads)?);
    }

    let flags = if use_rev { FLAG_REV } else { 0 };
    data.extend_from_slice(&[flags, 0, 0, 0]);
    data.extend_from_slice(&(num_blocks as u32).to_le_bytes());
    data.extend_from_slice(&(dict.len() as u32).to_le_bytes());
    data.extend_from_slice(&(sep_bytes.len() as u32).to_le_bytes());
    data.extend_from_slice(&dict);
    for off in sep_offsets {
        data.extend_from_slice(&off.to_le_bytes());
    }
    data.extend_from_slice(&sep_bytes);
    for off in block_offsets {
        data.extend_from_slice(&off.to_le_bytes());
    }
    data.extend_from_slice(&block_payloads);
    Ok(())
}

#[inline(always)]
fn lz_decode_into(mut src: &[u8], dict: &[u8], out: &mut [u8]) -> usize {
    let mut olen = 0usize;
    let dlen = dict.len();
    let mut last_dist = 0usize;
    while !src.is_empty() {
        let t = src[0];
        src = &src[1..];
        if t < 0x40 {
            let n = t as usize + 1;
            out[olen..olen + n].copy_from_slice(&src[..n]);
            olen += n;
            src = &src[n..];
        } else if t < 0x60 {
            let n = (t & 0x1f) as usize + 2;
            out[olen..olen + n].fill(0);
            olen += n;
        } else {
            let (mlen, dist) = if t < 0x80 {
                ((t & 0x1f) as usize + 3, last_dist)
            } else if t < 0xc0 {
                let m = (t & 0x3f) as usize + 3;
                let d = src[0] as usize + 1;
                src = &src[1..];
                last_dist = d;
                (m, d)
            } else {
                let m = if t < 0xff {
                    (t & 0x3f) as usize + 4
                } else {
                    let ex = src[0] as usize;
                    src = &src[1..];
                    67 + ex
                };
                let d = u16::from_le_bytes([src[0], src[1]]) as usize + 1;
                src = &src[2..];
                last_dist = d;
                (m, d)
            };
            if dist <= olen {
                let start = olen - dist;
                if dist >= mlen {
                    out.copy_within(start..start + mlen, olen);
                    olen += mlen;
                } else {
                    for k in 0..mlen {
                        out[olen + k] = out[start + k];
                    }
                    olen += mlen;
                }
            } else {
                let dict_back = dist - olen;
                let dict_start = dlen - dict_back;
                let from_dict = mlen.min(dict_back);
                out[olen..olen + from_dict]
                    .copy_from_slice(&dict[dict_start..dict_start + from_dict]);
                olen += from_dict;
                for k in 0..(mlen - from_dict) {
                    out[olen] = out[k];
                    olen += 1;
                }
            }
        }
    }
    olen
}

#[inline(always)]
fn scan_front_suffix_block(mut stream: &[u8], query: &[u8]) -> bool {
    if stream.is_empty() {
        return false;
    }
    let first_len = get_varint(&mut stream);
    let first = &stream[..first_len];
    stream = &stream[first_len..];

    let mut stack_cur = [0u8; 256];
    let mut heap_cur: Vec<u8> = Vec::new();
    let mut cur_len = first_len;
    if first_len <= stack_cur.len() {
        stack_cur[..first_len].copy_from_slice(first);
    } else {
        heap_cur.extend_from_slice(first);
    }

    let cur_slice: &[u8] = if heap_cur.is_empty() {
        &stack_cur[..cur_len]
    } else {
        &heap_cur[..cur_len]
    };
    let mut matched = cur_slice
        .iter()
        .zip(query)
        .take_while(|(a, b)| a == b)
        .count();
    if matched == cur_len && matched == query.len() {
        return true;
    }
    if matched < cur_len && (matched == query.len() || cur_slice[matched] > query[matched]) {
        return false;
    }

    while !stream.is_empty() {
        let lcp = get_varint(&mut stream);
        let lcs = get_varint(&mut stream);
        let mid_len = get_varint(&mut stream);
        let mid = &stream[..mid_len];
        stream = &stream[mid_len..];
        if lcp < matched {
            return false;
        }
        let prev_len = cur_len;
        let new_len = lcp + mid_len + lcs;
        if heap_cur.is_empty() && new_len <= stack_cur.len() {
            if lcs > 0 && lcp + mid_len != prev_len - lcs {
                stack_cur.copy_within(prev_len - lcs..prev_len, lcp + mid_len);
            }
            stack_cur[lcp..lcp + mid_len].copy_from_slice(mid);
        } else {
            if heap_cur.is_empty() {
                heap_cur.reserve(new_len.max(prev_len));
                heap_cur.extend_from_slice(&stack_cur[..prev_len]);
            }
            if new_len > heap_cur.len() {
                heap_cur.resize(new_len, 0);
            }
            if lcs > 0 && lcp + mid_len != prev_len - lcs {
                heap_cur.copy_within(prev_len - lcs..prev_len, lcp + mid_len);
            }
            heap_cur[lcp..lcp + mid_len].copy_from_slice(mid);
            heap_cur.truncate(new_len);
        }
        cur_len = new_len;

        if lcp == matched {
            let cur: &[u8] = if heap_cur.is_empty() {
                &stack_cur[..cur_len]
            } else {
                &heap_cur[..cur_len]
            };
            while matched < cur_len && matched < query.len() && cur[matched] == query[matched] {
                matched += 1;
            }
            if matched == cur_len && matched == query.len() {
                return true;
            }
            if matched < cur_len && (matched == query.len() || cur[matched] > query[matched]) {
                return false;
            }
        }
    }
    false
}

fn contains_compressed(section: &[u8], wire: &[u8]) -> bool {
    let flags = section[0];
    let num_blocks = read_u32(section, 4) as usize;
    let dict_len = read_u32(section, 8) as usize;
    let sep_len = read_u32(section, 12) as usize;
    let mut at = 16;
    let dict = &section[at..at + dict_len];
    at += dict_len;
    let sep_offs = &section[at..at + num_blocks * 4];
    at += num_blocks * 4;
    let sep_data = &section[at..at + sep_len];
    at += sep_len;
    let blk_offs = &section[at..at + (num_blocks + 1) * 4];
    at += (num_blocks + 1) * 4;
    let blk_data = &section[at..];

    let mut rev_stack = [0u8; 256];
    let rev_vec;
    let query: &[u8] = if (flags & FLAG_REV) != 0 {
        if wire.len() <= rev_stack.len() {
            for (dst, &src) in rev_stack[..wire.len()].iter_mut().zip(wire.iter().rev()) {
                *dst = src;
            }
            &rev_stack[..wire.len()]
        } else {
            rev_vec = wire.iter().copied().rev().collect::<Vec<u8>>();
            &rev_vec
        }
    } else {
        wire
    };

    let mut lo = 0usize;
    let mut hi = num_blocks - 1;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let s_start = read_u32(sep_offs, mid * 4) as usize;
        let s_end = read_u32(sep_offs, (mid + 1) * 4) as usize;
        if &sep_data[s_start..s_end] <= query {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }

    let b_start = read_u32(blk_offs, lo * 4) as usize;
    let b_end = read_u32(blk_offs, (lo + 1) * 4) as usize;
    let mut payload = &blk_data[b_start..b_end];
    let raw_len = get_varint(&mut payload);

    let mut stack_dec = [0u8; 2048];
    if raw_len <= stack_dec.len() {
        let decoded = lz_decode_into(payload, dict, &mut stack_dec[..raw_len]);
        scan_front_suffix_block(&stack_dec[..decoded], query)
    } else {
        let mut heap_dec = vec![0u8; raw_len];
        let decoded = lz_decode_into(payload, dict, &mut heap_dec);
        scan_front_suffix_block(&heap_dec[..decoded], query)
    }
}

// All offsets and lengths come from the linked index. Only the wire is untrusted.
pub fn contains(groups: &[[u32; 2]], data: &[u8], wire: &[u8]) -> bool {
    let has_compressed = groups.last().is_some_and(|g| g[0] == COMPRESSED_KEY);
    let direct_len = if has_compressed {
        groups.len() - 1
    } else {
        groups.len()
    };
    let direct = &groups[..direct_len];

    if let Ok(i) = direct.binary_search_by_key(&wire.len(), |g| g[0] as usize) {
        let end = groups.get(i + 1).map_or(data.len(), |g| g[1] as usize);
        let mut bytes = &data[groups[i][1] as usize..end];
        if bytes.len() == wire.len() {
            return bytes == wire;
        }
        let lo = number(&mut bytes);
        let hi = number(&mut bytes);
        if !wire.starts_with(bytes.split_off(..lo).unwrap())
            || !wire.ends_with(bytes.split_off(..wire.len() - hi).unwrap())
        {
            return false;
        }
        let width = hi - lo;
        let mut start = 0;
        let mut end = bytes.len() / width;
        while start < end {
            let mid = (start + end) / 2;
            match bytes[mid * width..][..width].cmp(&wire[lo..hi]) {
                core::cmp::Ordering::Less => start = mid + 1,
                core::cmp::Ordering::Greater => end = mid,
                core::cmp::Ordering::Equal => return true,
            }
        }
        return false;
    }

    if has_compressed {
        let start = groups[direct_len][1] as usize;
        return contains_compressed(&data[start..], wire);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_blocks_verify_exact_wire_membership_across_boundaries() {
        let mut wires = Vec::new();
        for n in 0..320u32 {
            let mut w = vec![6u8; 96];
            w[0] = (n & 0xff) as u8;
            w[1] = ((n >> 8) & 0xff) as u8;
            w[48] = ((n * 7) & 0xff) as u8;
            w[95] = ((n * 13) & 0xff) as u8;
            wires.push(w);
        }
        // Prefix chains, varied lengths, and long singletons across block boundaries.
        wires.push(vec![1u8; 300]);
        wires.push(vec![1u8; 299]);
        wires.push(vec![2u8; 400]);
        wires.push(vec![0u8; 1024]);
        let set: BTreeSet<&[u8]> = wires.iter().map(Vec::as_slice).collect();
        let (groups, data) = encode(&set).unwrap();
        assert_eq!(groups.last().map(|g| g[0]), Some(COMPRESSED_KEY));
        assert!(data.len() < wires.iter().map(Vec::len).sum::<usize>() / 3);

        for wire in &wires {
            assert!(contains(&groups, &data, wire));
            for pos in [0, 1, wire.len() / 2, wire.len() - 1] {
                let mut mutated = wire.clone();
                mutated[pos] ^= 1;
                assert_eq!(
                    contains(&groups, &data, &mutated),
                    set.contains(mutated.as_slice())
                );
            }
            let truncated = &wire[..wire.len() - 1];
            assert_eq!(contains(&groups, &data, truncated), set.contains(truncated));
            let mut extended = wire.clone();
            extended.push(0);
            assert_eq!(
                contains(&groups, &data, &extended),
                set.contains(extended.as_slice())
            );
        }
        assert!(!contains(&groups, &data, &[]));
    }

    #[test]
    fn narrow_and_compressed_groups_coexist_without_aliasing() {
        let mut wires = Vec::new();
        for i in 0..40u8 {
            let mut w = vec![9u8; 20];
            w[10] = i;
            wires.push(w);
        }
        for i in 0..80u8 {
            let mut w = vec![5u8; 40];
            w[0] = i;
            w[39] = i.wrapping_mul(3);
            wires.push(w);
        }
        wires.push(vec![7u8; 10]);
        wires.push(vec![8u8; 100]);

        let set: BTreeSet<&[u8]> = wires.iter().map(Vec::as_slice).collect();
        let (groups, data) = encode(&set).unwrap();
        for wire in &wires {
            assert!(contains(&groups, &data, wire));
            for i in [0, wire.len() / 2, wire.len() - 1] {
                let mut f = wire.clone();
                f[i] ^= 0x80;
                assert_eq!(contains(&groups, &data, &f), set.contains(f.as_slice()));
            }
        }
        assert!(!contains(&groups, &data, &[7u8; 11]));
        assert!(!contains(&groups, &data, &[8u8; 99]));
        let mut outside_narrow = [9u8; 20];
        outside_narrow[10] = 200;
        assert!(!contains(&groups, &data, &outside_narrow));
    }

    #[test]
    fn forward_and_reverse_orders_huge_wires_and_zero_runs_verify_exactly() {
        // Case 1: Varying suffix favors forward order, plus huge wires > stack buffers.
        let mut fwd_wires = Vec::new();
        for i in 0..200u16 {
            let mut w = vec![0u8; 80];
            w[0] = 6;
            w[1] = (i % 5) as u8;
            w[78] = (i & 0xff) as u8;
            w[79] = (i >> 8) as u8;
            fwd_wires.push(w);
        }
        // Huge wires exceeding both stack_cur (512) and stack_dec (4096).
        for i in 0..3u8 {
            let mut big = vec![0u8; 5000];
            big[0] = 1;
            big[2500] = i + 1;
            big[4999] = 40;
            fwd_wires.push(big);
        }
        let fwd_set: BTreeSet<&[u8]> = fwd_wires.iter().map(Vec::as_slice).collect();
        let (groups, data) = encode(&fwd_set).unwrap();
        for wire in &fwd_wires {
            assert!(contains(&groups, &data, wire));
            let mut f = wire.clone();
            let last = f.len() - 1;
            f[last] ^= 1;
            assert_eq!(contains(&groups, &data, &f), fwd_set.contains(f.as_slice()));
        }

        // Case 2: Varying prefix with shared suffix favors reverse order and dictionary.
        let mut rev_wires = Vec::new();
        for tmpl in 0..10u8 {
            for i in 0..60u16 {
                let mut w = vec![tmpl + 10; 90];
                w[0] = (i & 0xff) as u8;
                w[1] = (i >> 8) as u8;
                w[10..40].fill(0);
                w[89] = 40;
                rev_wires.push(w);
            }
        }
        let rev_set: BTreeSet<&[u8]> = rev_wires.iter().map(Vec::as_slice).collect();
        let (rgroups, rdata) = encode(&rev_set).unwrap();
        for wire in &rev_wires {
            assert!(contains(&rgroups, &rdata, wire));
            for pos in [0, 20, 89] {
                let mut f = wire.clone();
                f[pos] ^= 1;
                assert_eq!(
                    contains(&rgroups, &rdata, &f),
                    rev_set.contains(f.as_slice())
                );
            }
        }
        // Empty set and single-block compressed set.
        let (eg, ed) = encode(&BTreeSet::new()).unwrap();
        assert!(!contains(&eg, &ed, &[1, 2, 3]));
        assert!(!contains(&eg, &ed, &[]));
    }
}
