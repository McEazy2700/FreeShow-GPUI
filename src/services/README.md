# Planning Center Services

In **Settings → Planning Center Services**, choose one of the following ways to review an order of service.

- **Connect and read** uses your own Planning Center personal access token pair. Enter its application ID and secret directly in the native app. Keep the secret private. Select a service type, then an upcoming plan. Refresh reads the selected list again. Only use credentials for an account and organization you have permission to access.
- **Open plan JSON…** reads the local JSON response from the Services plan items endpoint. Include all pages together in the top-level `data` array and remove pagination links after merging. To include the service date and title, add the plan resource as `plan` alongside `data`. The reader accepts at most 2 MiB and 1,000 entries.

## Review the order

Items begin as blank shows with descriptive titles. **Match current shows** uses a local copy when exactly one show in the current project matches the title after case and whitespace normalization. Duplicate names and media items stay blank. Check the labels and review local actions and media before presenting. **Open service copy** archives the current session, then opens a new project with the sections, items and service lengths. Undo restores the original project.

This is a one-way import. No changes are sent back to Planning Center. The app does not fetch attachments, music, lyrics or arrangements. The copy has no automatic sync or live service control.

## Connection and privacy

Network requests use the Services v2 API at `api.planningcenteronline.com` over HTTPS, with no redirects or external links. The app reads up to ten pages per selection and 8 MiB total. The account fields are masked. **Clear session**, leaving this page or locking the output discards the connection. No credentials are written into the project. Imported titles, dates and identifiers are saved with the service. Treat these files as private.
