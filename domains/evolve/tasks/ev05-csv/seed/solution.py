def parse_row(line):
    return line.split(",")


def encode_row(fields):
    return ",".join(fields)
