#!/usr/bin/env python3
"""Generate the DICOM sample studies used to test large, compressed and
structurally complex instances (AURA-2390).

Usage: generate_dicom_samples.py [OUTPUT_DIR]

OUTPUT_DIR defaults to samples/dicom in this repository. Each study is written
to its own directory and replaced if it already exists:

  study_large     512x512 16-bit CT instances and one multi-frame instance,
                  Explicit VR Little Endian
  study_jpeg      the same kind of images in JPEG Lossless (Process 14, SV1)
  study_jpeg2000  the CT instances only, in JPEG 2000 Lossless, declared as
                  16 bits stored to match the codestream
  study_rle       the same kind of images in RLE Lossless
  study_private   small CT instances with private tags and nested sequences

UIDs and pixel values are derived from fixed names, so a second run produces
the same uncompressed files. The compressed files depend on the codec version.

Requires pydicom 3, numpy, dcmcjpeg and dcmcrle (DCMTK) and gdcmconv (GDCM).
"""
import pathlib
import shutil
import subprocess
import sys
import tempfile
import zlib

import numpy
import pydicom
from pydicom.dataset import Dataset, FileMetaDataset
from pydicom.sequence import Sequence
from pydicom.uid import ExplicitVRLittleEndian, generate_uid

CT_IMAGE_STORAGE = "1.2.840.10008.5.1.4.1.1.2"
MULTIFRAME_GRAYSCALE_WORD_SC = "1.2.840.10008.5.1.4.1.1.7.3"
PRIVATE_CREATOR = "HARMONY TEST"
PRIVATE_GROUP = 0x0011

# Each entry: study directory, arguments of the tool that compresses a file
# in place of the uncompressed copy. None leaves the file uncompressed.
COMPRESSED_STUDIES = {
    "study_jpeg": ["dcmcjpeg", "+e1"],
    "study_jpeg2000": ["gdcmconv", "--j2k"],
    "study_rle": ["dcmcrle"],
}


def uid(*names: str) -> str:
    """A UID that depends only on the given names."""
    return generate_uid(entropy_srcs=["harmony-examples", *names])


def pixels(name: str, frames: int, rows: int, columns: int) -> bytes:
    """Deterministic 12-bit image data: a gradient, a disc and low noise.

    The noise keeps every frame distinct and stops a codec from collapsing
    the image to almost nothing, so a compressed instance is still large.
    """
    seed = zlib.crc32(name.encode())
    noise = numpy.random.default_rng(seed).integers(0, 16, size=(frames, rows, columns))
    y, x = numpy.mgrid[0:rows, 0:columns]
    gradient = (x * 2000 // columns) + (y * 1000 // rows)
    image = numpy.empty((frames, rows, columns), dtype=numpy.uint16)
    for frame in range(frames):
        radius = rows // 8 + frame * rows // 32
        disc = ((x - columns // 2) ** 2 + (y - rows // 2) ** 2) < radius**2
        image[frame] = gradient + disc * 900 + noise[frame]
    return image.astype("<u2").tobytes()


def base_dataset(study: str, series: int, instance: int, sop_class: str) -> Dataset:
    """A dataset with the patient, study and series modules filled in."""
    sop_instance_uid = uid(study, str(series), str(instance))
    meta = FileMetaDataset()
    meta.MediaStorageSOPClassUID = sop_class
    meta.MediaStorageSOPInstanceUID = sop_instance_uid
    meta.TransferSyntaxUID = ExplicitVRLittleEndian
    meta.ImplementationClassUID = uid("implementation")

    dataset = Dataset()
    dataset.file_meta = meta
    dataset.SpecificCharacterSet = "ISO_IR 100"
    dataset.SOPClassUID = sop_class
    dataset.SOPInstanceUID = sop_instance_uid
    dataset.StudyInstanceUID = uid(study)
    dataset.SeriesInstanceUID = uid(study, str(series))
    dataset.StudyDate = "20260101"
    dataset.StudyTime = "120000"
    dataset.AccessionNumber = f"ACC-{study.upper()}"[:16]
    dataset.StudyDescription = f"Harmony sample {study}"
    dataset.SeriesDescription = f"Series {series}"
    dataset.PatientName = "Sample^Harmony"
    dataset.PatientID = f"PID-{study.upper()}"
    dataset.PatientBirthDate = "19700101"
    dataset.PatientSex = "O"
    dataset.ReferringPhysicianName = ""
    dataset.StudyID = "1"
    dataset.SeriesNumber = series
    dataset.InstanceNumber = instance
    return dataset


def add_image(dataset: Dataset, name: str, frames: int, rows: int, columns: int) -> None:
    """Add the image pixel module and matching pixel data."""
    dataset.SamplesPerPixel = 1
    dataset.PhotometricInterpretation = "MONOCHROME2"
    dataset.Rows = rows
    dataset.Columns = columns
    dataset.BitsAllocated = 16
    dataset.BitsStored = 12
    dataset.HighBit = 11
    dataset.PixelRepresentation = 0
    if frames > 1:
        dataset.NumberOfFrames = frames
    dataset.PixelData = pixels(name, frames, rows, columns)
    dataset["PixelData"].VR = "OW"


def declare_all_bits_stored(dataset: Dataset) -> None:
    """Declare that every allocated bit is stored.

    `gdcmconv --j2k` writes a codestream whose precision is BitsAllocated,
    whatever BitsStored says. A PACS that decodes the image reads the
    precision from the codestream and rewrites BitsStored to match, so a
    header that says 12 would not survive a transcoding.
    """
    dataset.BitsStored = dataset.BitsAllocated
    dataset.HighBit = dataset.BitsAllocated - 1


def ct_instance(study: str, series: int, instance: int, size: int) -> Dataset:
    dataset = base_dataset(study, series, instance, CT_IMAGE_STORAGE)
    dataset.Modality = "CT"
    dataset.ImageType = ["ORIGINAL", "PRIMARY", "AXIAL"]
    dataset.RescaleIntercept = "-1024"
    dataset.RescaleSlope = "1"
    dataset.ImagePositionPatient = [0, 0, instance]
    dataset.ImageOrientationPatient = [1, 0, 0, 0, 1, 0]
    dataset.PixelSpacing = [0.5, 0.5]
    add_image(dataset, f"{study}/{series}/{instance}", 1, size, size)
    return dataset


def multiframe_instance(study: str, series: int, instance: int, frames: int, size: int) -> Dataset:
    dataset = base_dataset(study, series, instance, MULTIFRAME_GRAYSCALE_WORD_SC)
    dataset.Modality = "OT"
    dataset.ConversionType = "SYN"
    dataset.ImageType = ["DERIVED", "SECONDARY"]
    dataset.RescaleIntercept = "0"
    dataset.RescaleSlope = "1"
    dataset.RescaleType = "US"
    dataset.PresentationLUTShape = "IDENTITY"
    dataset.BurnedInAnnotation = "NO"
    add_image(dataset, f"{study}/{series}/{instance}", frames, size, size)
    dataset.FrameIncrementPointer = pydicom.tag.Tag("FrameTime")
    dataset.FrameTime = "33"
    return dataset


def code_item(value: str, meaning: str) -> Dataset:
    item = Dataset()
    item.CodeValue = value
    item.CodingSchemeDesignator = "99HARMONY"
    item.CodeMeaning = meaning
    return item


def add_private_and_nested(dataset: Dataset, instance: int) -> None:
    """Add private elements of several VRs and sequences three levels deep."""
    block = dataset.private_block(PRIVATE_GROUP, PRIVATE_CREATOR, create=True)
    block.add_new(0x01, "LO", f"private text {instance}")
    block.add_new(0x02, "DS", "12.5")
    block.add_new(0x03, "US", 4242)
    block.add_new(0x04, "OB", bytes(range(256)) * 4)
    block.add_new(0x05, "UI", uid("private", str(instance)))

    # A private sequence that holds a private sequence.
    inner = Dataset()
    inner_block = inner.private_block(PRIVATE_GROUP, PRIVATE_CREATOR, create=True)
    inner_block.add_new(0x01, "LO", "innermost private item")
    inner_block.add_new(0x04, "OB", b"\x00\x01\x02\x03\xfe\xff")
    outer = Dataset()
    outer_block = outer.private_block(PRIVATE_GROUP, PRIVATE_CREATOR, create=True)
    outer_block.add_new(0x01, "LO", "outer private item")
    outer_block.add_new(0x10, "SQ", Sequence([inner, inner]))
    block.add_new(0x10, "SQ", Sequence([outer]))

    # Standard sequences, three levels deep, with two items at the top level.
    protocol = code_item("P1", "Protocol code")
    protocol.ProtocolContextSequence = Sequence([code_item("C1", "Context item")])
    for item in protocol.ProtocolContextSequence:
        item.ConceptNameCodeSequence = Sequence([code_item("N1", "Concept name")])
    first = Dataset()
    first.ScheduledProcedureStepID = "SPS1"
    first.RequestedProcedureID = "RP1"
    first.ScheduledProtocolCodeSequence = Sequence([protocol])
    second = Dataset()
    second.ScheduledProcedureStepID = "SPS2"
    second.RequestedProcedureID = "RP2"
    dataset.RequestAttributesSequence = Sequence([first, second])
    dataset.ProcedureCodeSequence = Sequence([code_item("PROC1", "Procedure code")])


def image_study(study: str) -> list[tuple[str, Dataset]]:
    """Two series: three 512x512 CT slices and one multi-frame instance.

    study_jpeg2000 has no multi-frame instance. Orthanc adds Shared and
    Per-Frame Functional Groups Sequences to a multi-frame JPEG 2000 instance
    when it transcodes it, so such an instance never comes back equal to its
    source and cannot serve as a comparison fixture.
    """
    instances = [
        (f"series_1/CT.1.{number}.dcm", ct_instance(study, 1, number, 512)) for number in (1, 2, 3)
    ]
    if study == "study_jpeg2000":
        return instances
    frames = 5 if study == "study_large" else 3
    instances.append(("series_2/MF.2.1.dcm", multiframe_instance(study, 2, 1, frames, 512)))
    return instances


def private_study(study: str) -> list[tuple[str, Dataset]]:
    instances = []
    for number in (1, 2):
        dataset = ct_instance(study, 1, number, 64)
        add_private_and_nested(dataset, number)
        instances.append((f"series_1/CT.1.{number}.dcm", dataset))
    return instances


def compress(command: list[str], path: pathlib.Path) -> None:
    """Replace `path` with the output of a `TOOL [ARGS] INPUT OUTPUT` codec."""
    with tempfile.TemporaryDirectory() as scratch:
        output = pathlib.Path(scratch) / path.name
        result = subprocess.run([*command, str(path), str(output)], capture_output=True, text=True)
        if result.returncode != 0 or not output.is_file():
            raise RuntimeError(
                f"{' '.join(command)} failed for {path} (exit {result.returncode}): "
                f"{result.stderr.strip() or result.stdout.strip()}"
            )
        shutil.move(output, path)


def write_study(output_dir: pathlib.Path, study: str, instances: list[tuple[str, Dataset]]) -> None:
    study_dir = output_dir / study
    if study_dir.exists():
        shutil.rmtree(study_dir)
    command = COMPRESSED_STUDIES.get(study)
    for relative_path, dataset in instances:
        path = study_dir / relative_path
        path.parent.mkdir(parents=True, exist_ok=True)
        if study == "study_jpeg2000":
            declare_all_bits_stored(dataset)
        dataset.save_as(path, enforce_file_format=True)
        if command is not None:
            compress(command, path)
        written = pydicom.dcmread(path, stop_before_pixels=True)
        print(f"{path}  {written.file_meta.TransferSyntaxUID.name}  {path.stat().st_size} bytes")


def main() -> int:
    default_dir = pathlib.Path(__file__).resolve().parent.parent / "samples" / "dicom"
    output_dir = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else default_dir
    for tool in sorted({command[0] for command in COMPRESSED_STUDIES.values()}):
        if shutil.which(tool) is None:
            print(f"Required tool not found on PATH: {tool}", file=sys.stderr)
            return 1

    write_study(output_dir, "study_large", image_study("study_large"))
    for study in COMPRESSED_STUDIES:
        write_study(output_dir, study, image_study(study))
    write_study(output_dir, "study_private", private_study("study_private"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
