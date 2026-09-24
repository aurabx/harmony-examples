# Legacy HTTP to FHIR Example

## What is this pipeline?

This example demonstrates how to accept HTTP requests from legacy systems and convert them to FHIR requests. It enables older applications to communicate with modern FHIR servers without needing to understand FHIR. This example is ideal for:

- Connecting legacy patient management systems to FHIR servers
- Migrating applications to FHIR incrementally
- Providing a FHIR-compatible facade for existing APIs
- Enabling legacy EMR/EHR systems to participate in FHIR exchanges

## How to add this pipeline to your Harmony instance

To use this pipeline in your Harmony deployment, follow the [Adding Pipelines guide](https://docs.runbeam.io/harmony/guides/adding-pipelines):

1. Create a new TOML file in your `pipelines/` directory
2. Copy the pipeline configuration from this example
3. Update the FHIR server target address
4. Customize JOLT transforms for your legacy API format
5. Harmony automatically discovers and loads the pipeline

## About Harmony and Runbeam

**Harmony** is a high-performance API gateway and proxy runtime built in Rust, designed for healthcare data integration, protocol translation, and advanced middleware processing.

**Runbeam** provides the cloud platform and ecosystem for deploying and managing Harmony instances.

- [Harmony Documentation](https://docs.runbeam.io/harmony)
- [Runbeam Cloud](https://runbeam.io)
- [GitHub Repository](https://github.com/runbeam/harmony)

---

## What This Example Demonstrates

- Accepting legacy flat JSON via HTTP POST
- JOLT transformation from legacy format to a FHIR R4 Patient
- Gender code mapping (M/F to male/female)
- Adding FHIR metadata and coding systems
- Sending the Patient to the FHIR create endpoint (`POST {base}/Patient`)
- Converting FHIR responses, including `OperationOutcome` errors, back to legacy format
- A method policy that only lets `POST` through

## Prerequisites

- Harmony Proxy installed
- Python 3 for the local FHIR stand-in (`fhir-server.py`, standard library only)

No network access is needed. The default backend is a local FHIR R4 stand-in. You can point the example at the public HAPI FHIR server instead (see [Using the public HAPI FHIR server](#using-the-public-hapi-fhir-server)).

## Configuration

### Network Settings

- **HTTP Listener**: `127.0.0.1:12900`
- **Endpoint Path**: `/api/patients` (`POST` only; other methods return `405`)
- **Content-Type**: `application/json`
- **FHIR backend**: `http://127.0.0.1:12988/baseR4` (local stand-in, target `fhir_server`)

### Pipeline Flow

```
Legacy System                  Harmony Proxy                    FHIR Server
    |                               |                               |
    |  POST /api/patients           |                               |
    |  (Legacy JSON)                |                               |
    |------------------------------>|                               |
    |                               |  Transform: Legacy -> FHIR    |
    |                               |------------------------------>|
    |                               |      POST /Patient            |
    |                               |      (FHIR Patient)           |
    |                               |                               |
    |                               |  FHIR Response                |
    |                               |<------------------------------|
    |                               |  Transform: FHIR -> Legacy    |
    |  Legacy JSON Response         |                               |
    |<------------------------------|                               |
```

## How to Run

1. **Start the FHIR stand-in** from this directory:
   ```bash
   python3 fhir-server.py 12988
   ```
   It serves FHIR R4 under `/baseR4` and prints each request it receives.

2. **Start the proxy** in another shell, from this directory:
   ```bash
   harmony-proxy --config config.toml
   ```

3. **Send a legacy patient**:
   ```bash
   curl -X POST http://127.0.0.1:12900/api/patients \
     -H "Content-Type: application/json" \
     -d '{
       "patient_id": "12345",
       "first_name": "John",
       "middle_name": "William",
       "last_name": "Smith",
       "dob": "1990-01-15",
       "gender": "M",
       "mrn": "MRN-001234",
       "ssn": "123-45-6789",
       "phone": "+1-555-123-4567",
       "email": "john.smith@email.com",
       "address_line1": "123 Main Street",
       "address_line2": "Apt 4B",
       "city": "Boston",
       "state": "MA",
       "zip": "02101",
       "country": "USA"
     }'
   ```

4. **FHIR Patient sent to the FHIR server** (`POST /baseR4/Patient`):
   ```json
   {
     "resourceType": "Patient",
     "id": "12345",
     "meta": {
       "profile": ["http://hl7.org/fhir/StructureDefinition/Patient"]
     },
     "identifier": [
       {
         "system": "http://hospital.org/mrn",
         "value": "MRN-001234",
         "type": {
           "coding": [
             {
               "system": "http://terminology.hl7.org/CodeSystem/v2-0203",
               "code": "MR"
             }
           ]
         }
       },
       {
         "system": "http://hl7.org/fhir/sid/us-ssn",
         "value": "123-45-6789",
         "type": {
           "coding": [
             {
               "system": "http://terminology.hl7.org/CodeSystem/v2-0203",
               "code": "SS"
             }
           ]
         }
       }
     ],
     "name": [
       {
         "use": "official",
         "family": "Smith",
         "given": ["John", "William"]
       }
     ],
     "telecom": [
       {
         "system": "phone",
         "use": "home",
         "value": "+1-555-123-4567"
       },
       {
         "system": "email",
         "use": "home",
         "value": "john.smith@email.com"
       }
     ],
     "gender": "male",
     "birthDate": "1990-01-15",
     "address": [
       {
         "use": "home",
         "type": "physical",
         "line": ["123 Main Street", "Apt 4B"],
         "city": "Boston",
         "state": "MA",
         "postalCode": "02101",
         "country": "USA"
       }
     ]
   }
   ```
   Every legacy field is optional. A missing field is left out of the Patient; it does not cause a transform error or a `null` gap in an array.

5. **Legacy response returned to the client** (`201 Created`):
   ```json
   {
     "resource_type": "Patient",
     "success": true,
     "version": "1",
     "last_modified": "2026-09-24T01:15:07Z",
     "patient_id": "standin-1",
     "identifiers": ["MRN-001234", "123-45-6789"],
     "api_version": "1.0"
   }
   ```
   `patient_id` is the id the FHIR server assigned. If the FHIR server rejects the Patient, the client gets the server's status code and the `OperationOutcome` as legacy errors:
   ```json
   {
     "resource_type": "OperationOutcome",
     "success": false,
     "errors": [{"level": "error", "code": "code-invalid", "message": "..."}],
     "api_version": "1.0"
   }
   ```

### Automated tests

`htest run legacy-to-fhir` starts the stand-in and Harmony, then runs the cases in `test.toml`. `hooks/tests.sh` reads the stand-in's request log. It checks that each FHIR Patient the stand-in received matches exactly, with no legacy keys left over. It also checks that Harmony logged no JOLT transform failures.

## Data Mapping

### Legacy to FHIR Field Mapping

Legacy fields use `snake_case`. Aliases are listed after the main name.

| Legacy Field | FHIR Path |
|--------------|-----------|
| `patient_id` | `id` |
| `first_name` | `name[0].given[0]` |
| `middle_name` | `name[0].given[1]` |
| `last_name` | `name[0].family` |
| `dob`, `date_of_birth`, `birth_date` | `birthDate` |
| `gender`, `sex` | `gender` (mapped) |
| `mrn`, `medical_record_number` | `identifier[]` with system `http://hospital.org/mrn`, type `MR` |
| `ssn` | `identifier[]` with system `http://hl7.org/fhir/sid/us-ssn`, type `SS` |
| `phone`, `phone_number` | `telecom[]` with system `phone` |
| `email`, `email_address` | `telecom[]` with system `email` |
| `address_line1`, `street` | `address[0].line[0]` |
| `address_line2` | `address[0].line[1]` |
| `city` | `address[0].city` |
| `state` | `address[0].state` |
| `zip`, `zip_code`, `postal_code` | `address[0].postalCode` |
| `country` | `address[0].country` |

### Gender Code Mapping

| Legacy Value | FHIR Value |
|--------------|------------|
| `M` or `m` | `male` |
| `F` or `f` | `female` |
| Other | Passed through unchanged |

A passed-through value that is not a FHIR gender code (`male`, `female`, `other`, `unknown`) is rejected by the FHIR server. The client gets the error in legacy format.

### FHIR to Legacy Response Mapping

| FHIR Path | Legacy Field |
|-----------|--------------|
| `id` | `patient_id` |
| `resourceType` | `resource_type` |
| `meta.versionId` | `version` |
| `meta.lastUpdated` | `last_modified` |
| `identifier[].value` | `identifiers[]` |
| `issue[].severity`, `code`, `diagnostics` | `errors[].level`, `code`, `message` |
| (`resourceType` is not `OperationOutcome`) | `success: true` |
| (`resourceType` is `OperationOutcome`) | `success: false` |

## Files

- `config.toml` - Main proxy configuration and the FHIR server target
- `pipelines/legacy-to-fhir.toml` - Pipeline definition, middleware and the POST-only policy
- `transforms/legacy-to-fhir-patient.json` - Legacy to FHIR JOLT spec
- `transforms/fhir-response-to-legacy.json` - FHIR to legacy response spec
- `fhir-server.py` - Local FHIR R4 stand-in used as the default backend
- `test.toml`, `hooks/tests.sh` - htest cases and request-log checks
- `README.md` - This documentation

## Extending the Example

### Supporting Multiple Field Names

List aliases in the shift key, separated by `|`:

```json
"dob|date_of_birth|birth_date": "pt.birthDate"
```

Add more aliases as needed for your legacy system.

### Adding More Identifiers

Stage each identifier kind under its own key in `ident`, and put its system URL in `consts`. The last shift collects every `ident` entry into `identifier[]`:

```json
"drivers_license": {
  "@": "ident.dl.value",
  "@(2,consts.dl_system)": "ident.dl.system"
}
```

harmony-jolt `#` literals cannot contain dots, so URLs go in `consts` and are read with `@(2,consts.name)`.

### Using the public HAPI FHIR server

To send patients to the public HAPI FHIR R4 test server, change the target in `config.toml`:

```toml
[targets.fhir_server]
connection.host = "hapi.fhir.org"
connection.port = 443
connection.protocol = "https"
connection.base_path = "/baseR4"
timeout_secs = 60
```

You do not need to start `fhir-server.py`. HAPI is a public server: do not send real patient data to it. For your own FHIR server, set the host, port and `base_path` the same way. The htest suite always uses the local stand-in.

## Troubleshooting

### Transform Errors

Both transforms use `fail_on_error = false`. A failing spec does not fail the request. Harmony logs a `JOLT transform failed` warning and sends the untransformed body on. Check the Harmony log for these warnings:
```bash
grep "JOLT transform failed" tmp/harmony_legacy_to_fhir.log
```

### Gender Mapping Issues

If gender values aren't mapping correctly, verify your legacy system's gender codes and update the mapping in the JOLT spec.

### Missing Required FHIR Fields

The transform adds sensible defaults, but some FHIR servers may require additional fields. Check the FHIR server's CapabilityStatement for requirements.

## Next Steps

- See [FHIR to Legacy](../fhir-to-legacy/) for the reverse transformation
- Explore [Transform Example](../transform/) for more JOLT patterns
- Check [FHIR Integration](../fhir/) for direct FHIR proxying

## References

- [FHIR R4 Patient Resource](https://hl7.org/fhir/R4/patient.html)
- [FHIR Identifier Coding](https://www.hl7.org/fhir/v2/0203/index.html)
- [JOLT Transform Specification](https://github.com/bazaarvoice/jolt)
- [Harmony Transform Middleware](https://docs.runbeam.io/harmony/middleware/transform)
