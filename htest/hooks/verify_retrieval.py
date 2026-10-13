"""Compare retrieved DICOM files with the source study.

Usage: verify_retrieval.py SOURCE_DIR RETRIEVED_DIR

Every source instance must be retrieved exactly once, with the same study,
series, SOP class, dimensions, pixel data, private elements and sequences.
Exits 0 on a match and 1 otherwise.

Pixel data is compared in one of two ways, and the summary says which:

  raw      The stored bytes of PixelData are compared. Used when both files
           have the same transfer syntax, or both are uncompressed.
  decoded  Both files are decoded to uncompressed with `gdcmconv --raw` and
           the decoded bytes are compared. Used when a PACS or a gateway
           changed the transfer syntax on the way, which changes the stored
           bytes of a compressed image without changing the image.
"""
import pathlib
import shutil
import subprocess
import sys
import tempfile

import pydicom
from pydicom.dataelem import DataElement
from pydicom.dataset import Dataset

PIXEL_DATA = (0x7FE0, 0x0010)
COMPARED_FIELDS = (
    "StudyInstanceUID",
    "SeriesInstanceUID",
    "SOPClassUID",
    "Rows",
    "Columns",
    "NumberOfFrames",
    # These decide how identical pixel bytes are read.
    "BitsAllocated",
    "BitsStored",
    "HighBit",
    "PixelRepresentation",
    "PhotometricInterpretation",
    "SamplesPerPixel",
)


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


def transfer_syntax(dataset: Dataset):
    """The transfer syntax UID from the file meta group, or None."""
    meta = getattr(dataset, "file_meta", None)
    return getattr(meta, "TransferSyntaxUID", None)


def needs_decoding(expected: Dataset, actual: Dataset) -> bool:
    """True when the stored pixel bytes of the two files are not comparable."""
    expected_ts, actual_ts = transfer_syntax(expected), transfer_syntax(actual)
    if expected_ts is None or actual_ts is None or expected_ts == actual_ts:
        return False
    return expected_ts.is_compressed or actual_ts.is_compressed


def decoded_pixels(dataset: Dataset) -> bytes:
    """The pixel data of `dataset` after `gdcmconv --raw` decoded it."""
    if shutil.which("gdcmconv") is None:
        raise RuntimeError("gdcmconv not found on PATH; it is needed to compare images whose transfer syntax changed")
    with tempfile.TemporaryDirectory() as scratch:
        output = pathlib.Path(scratch) / "decoded.dcm"
        result = subprocess.run(
            ["gdcmconv", "--raw", str(dataset.filename), str(output)],
            capture_output=True,
            text=True,
        )
        if result.returncode != 0 or not output.is_file():
            raise RuntimeError(
                f"gdcmconv --raw failed for {dataset.filename} (exit {result.returncode}): "
                f"{result.stderr.strip() or result.stdout.strip()}"
            )
        return bytes(pydicom.dcmread(output)[PIXEL_DATA].value)


def compare_pixels(uid: str, expected: Dataset, actual: Dataset) -> tuple[bool, str]:
    """Compare pixel data. Returns (matches, comparison used)."""
    expected_pixels = expected.get(PIXEL_DATA)
    actual_pixels = actual.get(PIXEL_DATA)
    if expected_pixels is None or actual_pixels is None:
        print(f"NO PIXEL DATA   {uid} (source={expected_pixels is not None}, retrieved={actual_pixels is not None})")
        return False, "none"

    if needs_decoding(expected, actual):
        mode = "decoded"
        try:
            expected_bytes, actual_bytes = decoded_pixels(expected), decoded_pixels(actual)
        except RuntimeError as error:
            print(f"DECODE FAILED   {uid}: {error}")
            return False, mode
    else:
        mode = "raw"
        expected_bytes, actual_bytes = bytes(expected_pixels.value), bytes(actual_pixels.value)

    if expected_bytes != actual_bytes:
        print(
            f"PIXEL MISMATCH  {uid} ({mode}: source {len(expected_bytes)} bytes, "
            f"retrieved {len(actual_bytes)} bytes; transfer syntax "
            f"{transfer_syntax(expected)} -> {transfer_syntax(actual)})"
        )
        return False, mode
    return True, mode


def element_value(element: DataElement):
    """A value that compares equal for two encodings of the same element."""
    value = element.value
    if isinstance(value, (bytes, bytearray)):
        return bytes(value)
    if isinstance(value, (list, pydicom.multival.MultiValue)):
        return [str(item) for item in value]
    return str(value)


def structure_differences(expected: Dataset, actual: Dataset, path: str = "") -> list[str]:
    """Differences in the private elements and sequences of two datasets.

    Sequences are followed to any depth, and every element inside a sequence
    item is compared, so a nested value that was dropped or changed is found.
    """
    differences = []
    in_item = bool(path)

    def compared(element: DataElement) -> bool:
        tag = element.tag
        return (tag.is_private or element.VR == "SQ" or in_item) and tag.element != 0

    for element in actual:
        if compared(element) and element.tag not in expected:
            differences.append(f"{path}({element.tag.group:04X},{element.tag.element:04X}) not in the source")
    for element in expected:
        tag = element.tag
        if not compared(element):
            continue
        label = f"{path}({tag.group:04X},{tag.element:04X})"
        if tag not in actual:
            differences.append(f"{label} missing")
            continue
        other = actual[tag]
        if element.VR != other.VR:
            differences.append(f"{label} VR {element.VR} != {other.VR}")
            continue
        if element.VR == "SQ":
            if len(element.value) != len(other.value):
                differences.append(f"{label} has {len(other.value)} items, expected {len(element.value)}")
                continue
            for index, (expected_item, actual_item) in enumerate(zip(element.value, other.value)):
                differences.extend(structure_differences(expected_item, actual_item, f"{label}[{index}]."))
        elif element_value(element) != element_value(other):
            differences.append(f"{label} value differs")
    return differences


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

    comparisons = {}
    for uid in sorted(set(source) & set(retrieved)):
        expected, actual = source[uid], retrieved[uid]
        pixels_match, mode = compare_pixels(uid, expected, actual)
        comparisons[mode] = comparisons.get(mode, 0) + 1
        ok = ok and pixels_match
        for field in COMPARED_FIELDS:
            if getattr(expected, field, None) != getattr(actual, field, None):
                print(f"FIELD MISMATCH  {uid} {field}: {getattr(expected, field, None)!r} != {getattr(actual, field, None)!r}")
                ok = False
        for difference in structure_differences(expected, actual):
            print(f"STRUCTURE       {uid} {difference}")
            ok = False

    summary = ", ".join(f"{mode} {count}" for mode, count in sorted(comparisons.items()))
    print(f"  pixel comparison:    {summary or 'none'}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
