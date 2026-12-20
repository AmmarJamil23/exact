"""Read class definitions from these thin arm64 releases, including stripped ones."""
from struct import unpack_from


def classes(image):
    def read(fmt, offset):
        return unpack_from("<" + fmt, image, offset)

    magic, cpu, _, kind, count, length = read("6I", 0)
    assert (magic, cpu, kind) == (0xfeedfacf, 0x100000c, 2)
    records = None
    end = 32 + length
    pos = 32
    for _ in range(count):
        cmd, size = read("2I", pos)
        assert 8 <= size <= end - pos
        if cmd == 0x19 and image[pos+8:pos+15] == b"__TEXT\0":
            base, _, start, total = read("4Q", pos + 24)
            stop = start + total
            n, = read("I", pos + 64)
            assert 72 + 80*n == size and stop <= len(image)
            for i in range(n):
                name, _, addr, span, offset = read("16s16s2QI", pos + 72 + 80*i)
                if name.rstrip(b"\0") == b"__swift5_types":
                    assert records is None and span % 4 == 0
                    assert addr - base == offset - start and start <= offset <= offset + span <= stop
                    records = range(offset, offset + span, 4)
        pos += size
    assert pos == end and records

    def target(p):
        assert start <= p <= stop - 4
        delta, = read("i", p)
        assert start <= p + delta < stop and delta != 0
        return p + delta

    names = []
    for p in records:
        descriptor = target(p)
        # These releases use direct Swift type descriptors (Swift ABI).
        assert descriptor % 4 == 0
        flags, = read("I", descriptor)
        kind = flags & 31
        assert kind in (16, 17, 18)
        if kind == 16:
            text = target(descriptor + 8)
            names.append(image[text:image.index(b"\0", text, stop)].decode("utf-8"))
    return names
