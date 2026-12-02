#!/usr/bin/env python3
"""The did:key of SHADI agents derived from a human seed, in Python.

    shadi_did.py ID [ID ...]        print the did:key of each agent id
                                    (the seed is $SLIM_HUMAN_SEED)

An agent's key is HKDF-SHA256 (salt "shadi-agent-derive", info = the agent id)
of the seed, as an Ed25519 signing key; its DID is the did:key of the public
key. This is how `agentbridge` derives it (shadi_identity::AgentIdentity), so
the output is the allow-list for SLIM_MEMBER_DIDS when the ids change. The
human is the agent named "human".

Pure Python, no dependencies; Ed25519 is the RFC 8032 reference construction.
"""
import hashlib
import hmac
import os
import sys

P = 2**255 - 19
D = -121665 * pow(121666, P - 2, P) % P
Q = 2**252 + 27742317777372353535851937790883648493
I = pow(2, (P - 1) // 4, P)


def inv(x):
    return pow(x, P - 2, P)


def recover_x(y, sign):
    xx = (y * y - 1) * inv(D * y * y + 1) % P
    x = pow(xx, (P + 3) // 8, P)
    if (x * x - xx) % P:
        x = x * I % P
    return P - x if x & 1 != sign else x


GY = 4 * inv(5) % P
G = (recover_x(GY, 0), GY, 1, recover_x(GY, 0) * GY % P)


def add(a, b):
    A = (a[1] - a[0]) * (b[1] - b[0]) % P
    B = (a[1] + a[0]) * (b[1] + b[0]) % P
    C = 2 * a[3] * b[3] * D % P
    DD = 2 * a[2] * b[2] % P
    E, F, G_, H = B - A, DD - C, DD + C, B + A
    return (E * F % P, G_ * H % P, F * G_ % P, E * H % P)


def mul(s, point):
    result = (0, 1, 1, 0)
    while s:
        if s & 1:
            result = add(result, point)
        point = add(point, point)
        s >>= 1
    return result


def encode_point(point):
    x, y, z, _ = point
    zi = inv(z)
    x, y = x * zi % P, y * zi % P
    return (y | ((x & 1) << 255)).to_bytes(32, "little")


def expand(seed):
    h = hashlib.sha512(seed).digest()
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    return a, h[32:]


def public_key(seed):
    a, _ = expand(seed)
    return encode_point(mul(a, G))


def hkdf_sha256(secret, salt, info, length=32):
    prk = hmac.new(salt, secret, hashlib.sha256).digest()
    out, block, counter = b"", b"", 1
    while len(out) < length:
        block = hmac.new(prk, block + info + bytes([counter]), hashlib.sha256).digest()
        out += block
        counter += 1
    return out[:length]


ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"


def base58(data):
    n = int.from_bytes(data, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = ALPHABET[r] + out
    return "1" * (len(data) - len(data.lstrip(b"\0"))) + out


def signing_seed(agent_id, human_seed):
    return hkdf_sha256(human_seed.encode(), b"shadi-agent-derive", agent_id.encode())


def did_key(agent_id, human_seed):
    return "did:key:z" + base58(b"\xed\x01" + public_key(signing_seed(agent_id, human_seed)))


if __name__ == "__main__":
    human_seed = os.environ.get("SLIM_HUMAN_SEED")
    if not human_seed or len(sys.argv) < 2:
        sys.exit(__doc__)
    for agent_id in sys.argv[1:]:
        print(f"{agent_id}\t{did_key(agent_id, human_seed)}")
