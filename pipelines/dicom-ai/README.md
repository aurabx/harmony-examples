# DICOM to AI Gateway

This example bridges a PACS to a cloud AI service. Harmony receives DICOM instances over C-STORE. It reshapes each instance's metadata into a JSON request and POSTs it to the AI service.

## Use Case

Imaging departments want AI analysis without changing how their PACS sends studies. This example shows how to:

- Receive DICOM instances from a modality or PACS
- Extract the metadata an AI service needs
- Send a clean JSON request to an HTTP API

## Architecture

```
PACS/Modality -> C-STORE -> Harmony (dicom_flatten -> JOLT transform) -> HTTP POST -> AI service
```

## Configuration

### DICOM listener (SCP)
- **AET**: `AI_GATEWAY`
- **Port**: `13500`
- **Operations**: C-ECHO and C-STORE

### AI service target
The `ai_service` target in `config.toml` is a local stand-in for a cloud AI API. It points at `http://127.0.0.1:13510`. The htest webhook mock listens there during tests. The backend sends each request to the path `/v1/analyze`, set by `path_prefix` in `pipelines/dicom-to-ai.toml`.

### Middleware
1. `dicom_flatten` turns the C-STORE dataset from DICOM JSON into flat key/value pairs. Keys are 8-digit uppercase hex tags with no punctuation, for example `00100020` for PatientID. The request it produces looks like this:

   ```json
   {
     "command": { "...": "DIMSE command fields" },
     "dataset": {
       "00100020": "PID156695",
       "00100010": "Brown^Jane",
       "0020000D": "1.2.826.0.1.3680043.9.7133.3280065491876470",
       "00080060": "CT"
     },
     "file": "<path of the received instance>"
   }
   ```

2. `transform_to_json` applies `transforms/dicom_to_ai.json`. The transform middleware wraps its input as `{"data": <request>, "context": {...}}`, so the spec reads tags from `data.dataset`. The output replaces the request body. The DIMSE command, the file path and any unmapped tags are dropped.

### Output
This is the body the AI service receives for `samples/dicom/study_1/series_1/CT.1.1.dcm`. It was captured from a test run:

```json
{
  "imaging": {
    "bodyPart": "CHEST",
    "modality": "CT",
    "seriesInstanceUid": "1.2.826.0.1.3680043.9.7133.1734441961856038",
    "sopInstanceUid": "1.2.826.0.1.3680043.9.7133.2677554575065585"
  },
  "patient": {
    "id": "PID156695",
    "name": "Brown^Jane"
  },
  "processing": {
    "priority": "normal",
    "requestType": "DICOM_ANALYSIS",
    "source": "pacs_gateway"
  },
  "study": {
    "accessionNumber": "ACC6736409",
    "date": "20231117",
    "description": "CT Pulmonary Angiogram",
    "instanceUid": "1.2.826.0.1.3680043.9.7133.3280065491876470"
  }
}
```

The request carries no timestamp. The JOLT engine has no substitution for values such as `${now}`, so a literal placeholder would reach the AI service unchanged.

## Running the test

The htest harness starts the webhook mock, starts Harmony and sends one instance with `storescu`. From the repository root:

```bash
cd htest && cargo build && cd ..
./htest/target/debug/htest --examples-dir . run dicom-ai --strict
```

`hooks/tests.sh` checks that the mock received exactly one request. It checks the patient, study and imaging fields against the sample instance. It also checks that none of the raw request keys (`command`, `dataset`, `file`) reached the AI service. The recorded body is saved to `tmp/received.json`.

Requirements: dcmtk (`echoscu`, `storescu`), `curl` and `python3` on `PATH`.

## Running against a real AI service

1. Point your PACS or modality at AET `AI_GATEWAY` on port `13500`.
2. Change the target in `config.toml` to your AI service:
   ```toml
   [targets.ai_service]
   connection.host = "your-ai-service.example.com"
   connection.port = 443
   connection.protocol = "https"
   ```
3. Set `path_prefix` in `pipelines/dicom-to-ai.toml` to your service's endpoint path.
4. Start Harmony from this directory:
   ```bash
   harmony-proxy --config config.toml
   ```
5. Watch the log at `./tmp/harmony_dicom_ai.log`.

## Customization

### Adding metadata fields
Add a tag to the `data.dataset` block of the shift spec in `transforms/dicom_to_ai.json`. Use the 8-digit uppercase hex tag as the key:

```json
{
  "operation": "shift",
  "spec": {
    "data": {
      "dataset": {
        "00080090": "study.referringPhysician"
      }
    }
  }
}
```

### Adding authentication
Add headers to the HTTP backend in `pipelines/dicom-to-ai.toml`. Keep the key out of the file and inject it from your secrets store at deploy time:

```toml
[backends.ai_cloud_api.options]
headers = { "Content-Type" = "application/json", "Authorization" = "Bearer <token from your secrets store>" }
```

## Security Considerations

- Restrict access to DICOM port 13500 with a firewall.
- Use HTTPS for the AI service in any real deployment.
- The request contains PHI (patient ID and name). Confirm your AI provider's handling meets HIPAA, GDPR or your local rules. Remove fields from the spec that the service does not need.

## Troubleshooting

1. **C-STORE rejected or association refused**
   - Check that the calling side uses AET `AI_GATEWAY` and port `13500`.
2. **Fields missing from the AI request**
   - Confirm the instance carries the tag with `dcmdump`.
   - Check that the spec key is the uppercase hex tag, for example `0020000D` and not `0020000d` or `(0020,000D)`.
3. **AI service never called**
   - Search the log for `HTTP backend targeting`. It shows the URL Harmony used.

## Related Examples

- [DICOM Backend](../dicom-backend/) - HTTP to DICOM conversion
- [DICOM Receiver](../dicom-scp/) - Basic DICOM SCP setup
- [Data Transformation](../transform/) - JOLT transformations
- [HTTP with Middleware](../http-with-middleware/) - Middleware chain examples
