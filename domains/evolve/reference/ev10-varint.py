def encode(n):
    if n < 0 or n >= 1 << 64:
        raise ValueError("out of range")
    out = bytearray()
    while True:
        byte = n & 0x7F
        n >>= 7
        if n:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def decode(data):
    result = 0
    shift = 0
    for i, byte in enumerate(bytes(data)):
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            consumed = i + 1
            # canonical form: the encoding must be the shortest possible, so the
            # last byte is non-zero unless the value is exactly zero in one byte.
            if consumed > 1 and (byte & 0x7F) == 0:
                raise ValueError("non-canonical varint")
            if result >= 1 << 64:
                raise ValueError("varint overflows 64 bits")
            return result, consumed
        shift += 7
        if shift > 63:
            raise ValueError("varint too long")
    raise ValueError("truncated varint")
