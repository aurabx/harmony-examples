"""Compare retrieved DICOM files with the source study.

Usage: verify_retrieval.py SOURCE_DIR RETRIEVED_DIR

Every source instance must be retrieved exactly once, with the same study,
series, SOP class, dimensions and pixel data. Exits 0 on a match and 1 otherwise.
"""
import pathlib
import sys

import pydicom

PIXEL_DATA = (0x7FE0, 0x0010)
COMPARED_FIELDS = ("StudyInstanceUID", "SeriesInstanceUID", "SOPClassUID", "Rows", "Columns")


def load(directory: pathlib.Path) -> dict:
    datasets = {}
    for path in sorted(directory.rglob("*")):
        if not path.is_file():
            continue
        try:
            dataset = pydicom.dcmread(path, force=True)
        except Exception as error:
            print(f"UNREADABLE      {path}: {error}")
            continue
        uid = str(getattr(dataset, "SOPInstanceUID", ""))
        if not uid:
            print(f"NO SOP UID      {path}")
            continue
        datasets[uid] = dataset
    return datasets


def main() -> int:
    source_dir, retrieved_dir = map(pathlib.Path, sys.argv[1:3])
    source = load(source_dir)
    retrieved = load(retrieved_dir)
    print(f"  source instances:    {len(source)}")
    print(f"  retrieved instances: {len(retrieved)}")

    ok = bool(source)
    for uid in sorted(set(source) - set(retrieved)):
        print(f"MISSING         {uid}")
        ok = False
    for uid in sorted(set(retrieved) - set(source)):
        print(f"UNEXPECTED      {uid}")
        ok = False

    for uid in sorted(set(source) & set(retrieved)):
        expected, actual = source[uid], retrieved[uid]
        expected_pixels = expected.get(PIXEL_DATA)
        actual_pixels = actual.get(PIXEL_DATA)
        if expected_pixels is None or actual_pixels is None:
            print(f"NO PIXEL DATA   {uid} (source={expected_pixels is not None}, retrieved={actual_pixels is not None})")
            ok = False
        elif bytes(expected_pixels.value) != bytes(actual_pixels.value):
            print(f"PIXEL MISMATCH  {uid} (source {len(expected_pixels.value)} bytes, retrieved {len(actual_pixels.value)} bytes)")
            ok = False
        for field in COMPARED_FIELDS:
            if getattr(expected, field, None) != getattr(actual, field, None):
                print(f"FIELD MISMATCH  {uid} {field}: {getattr(expected, field, None)!r} != {getattr(actual, field, None)!r}")
                ok = False

    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
