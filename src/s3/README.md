# Manual S3 backup exchange

Open **Settings → S3 backups** or **Library → S3 backups**. Opening this page sends no traffic. Only the local operator can confirm a transfer. Imported settings, scheduled actions and remote controls cannot start one.

## Connect for one session

1. For AWS S3, leave **Endpoint** empty and enter the bucket's region. A blank region means `us-east-1`. For a compatible service, enter the trusted HTTPS host and optional port, for example `https://storage.example.org:9443`. Compatible services use path-style requests. Use `auto` for a provider that requires it.
2. Enter the bucket and optional backup prefix. The prefix may also follow the bucket as in `team/meetings`. Spaces and Unicode are encoded in the object path.
3. Enter the access key ID, secret key and, for temporary credentials, the session token. Use a short-lived key limited to this bucket and prefix. The app masks these fields and does not save them to disk. The selected server receives a signature, access key ID and any session token. Verify the destination before confirming.
4. **Forget session**, leaving this page, locking the operator or closing the application discards the connection settings. Cancelling interrupts the client. A server may already have accepted an upload, so check the bucket before retrying.

## Review a shared backup

Choose **Get current** or **Get previous**, check the full address and choose **Download for review**. The only shared objects read are `current.zip` and `previous.zip`. The app checks the ZIP and stages a temporary migration snapshot. Choose **Review in Library** to see the migration report. **Keep a copy** creates a separate local library. **Cancel** discards the review. Neither operation opens a project automatically. The migration tool excludes server credentials and machine settings. Check media links and actions before presenting.

## Create a separate archive

Choose **Choose ZIP to upload…** and select a local FreeShow library backup. The app checks a snapshot and shows the file name, size, document count, private shows, skipped shows and destination. Only choose **Upload this ZIP** when you have permission to send the entire original archive. It can contain private notes, settings and embedded data that the migration tool would omit. The uploaded bytes come from the reviewed snapshot, even if the original file changes later.

The destination is `<prefix>/manual-backups/freeshow-<random UUID>.zip`. The request signs `If-None-Match: *`. A conflict fails without a replacement attempt. The app never uploads to the shared pair, deletes objects, or synchronizes automatically. Use a provider that enforces conditional writes and grant only `GetObject` for the two shared keys and `PutObject` under `manual-backups/`. There is no need for bucket listing, deletion or shared-key write permissions.

## Limits and verification

- Transfers use HTTPS, native trusted roots, AWS Signature Version 4, a 90-second request deadline and one request per confirmation. No redirects, plaintext endpoints, automatic retries, proxy discovery, environment credential lookup or response-body logging.
- Maximum 64 MiB per ZIP, 512 MiB declared expanded contents and 20,000 members. Use a standard, single-disk ZIP with readable shows. The existing migration size, path and checksum checks also apply. ZIP64, encrypted archives and multipart transfers are unsupported. Uploads accept local show and portable configuration documents. Separate media files, credential stores and unrelated attachments are rejected.
- Temporary ZIP and migration files are removed when the check or review ends. As with local migration, an abrupt system shutdown can interrupt temporary-file cleanup. The app keeps no S3 credential file, cloud cache or automatic service.
- Run `cargo test --locked -p freeshow-gpui s3`. Tests cover published AWS example signatures, request targets, conditional writes, credentials in headers, a plaintext loopback peer, mocked provider responses, archive bounds and a discardable migration review. No live bucket or user credential is used. Provider interoperability still requires testing against the chosen service.
