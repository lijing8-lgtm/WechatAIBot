import sys, hashlib, struct
sys.path.insert(0, '/tmp/pylibs')
import pefile

def rt_icons_from_pe(path):
    """exe 内 RT_ICON (id=3) 各 index 的原始字节"""
    pe = pefile.PE(path, fast_load=True)
    pe.parse_data_directories(directories=[pefile.DIRECTORY_ENTRY['IMAGE_DIRECTORY_ENTRY_RESOURCE']])
    out = {}
    for entry in pe.DIRECTORY_ENTRY_RESOURCE.entries:
        if entry.id == 3:  # RT_ICON
            for res in entry.directory.entries:
                for lang in res.directory.entries:
                    off = lang.data.struct.OffsetToData
                    out[res.id] = bytes(pe.get_memory_mapped_image()[off:off + lang.data.struct.Size])
    return out

def rt_icons_from_ico(path):
    """.ico 内各目录项引用的图像字节"""
    d = open(path, 'rb').read()
    cnt = struct.unpack('<H', d[4:6])[0]
    out = {}
    for i in range(cnt):
        w, h, c, _r, planes, bpp, dsize, doff = struct.unpack('<BBBBHHII', d[6 + i * 16:22 + i * 16])
        out[i + 1] = d[doff:doff + dsize]  # RT_ICON index 从 1 起
    return out

kind, a, b = sys.argv[1], sys.argv[2], sys.argv[3]
A = rt_icons_from_pe(a) if kind == 'pe' else rt_icons_from_ico(a)
B = rt_icons_from_ico(b)
ha = {k: hashlib.sha256(v).hexdigest()[:12] for k, v in A.items()}
hb = {k: hashlib.sha256(v).hexdigest()[:12] for k, v in B.items()}
same = all(ha.get(k) == hb.get(k) for k in set(ha) | set(hb))
print('entries A:', len(ha), 'entries B:', len(hb), '=> IDENTICAL:', same)
for k in sorted(set(ha) | set(hb)):
    mark = 'OK ' if ha.get(k) == hb.get(k) else 'DIFF'
    print(' ', mark, 'icon#' + str(k), ha.get(k), hb.get(k))
