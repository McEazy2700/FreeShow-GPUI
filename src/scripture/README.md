# Scripture

## Add or compare local Bibles

1. Open **Scripture** and choose **Import Bible XML**. You can import OpenSong, Zefania, OSIS and Beblia XML files. Use editions you have permission to present. Imports stay on this device.
2. Choose a primary edition, book and chapter. Search accepts a reference such as `John 3:16-18`, a list such as `John 3:1,3;4:1`, or words in the primary edition. Press Enter or choose **Find**. Exact references select the matching verses. For word searches, select rows individually or use **Select all**. One passage can contain up to 250 verses.
3. To compare two editions, choose **+ Pair** beside the second edition. The drawer shows both versions side by side. The last pair is remembered when reopening that primary edition. Choose **Unpair** to return to a single version.
4. If the book names differ between languages, select the primary book, choose **Link books**, and select its equivalent in the second edition. **Match by name** removes that link. Book links are saved for that specific pair and direction. Check the references and wording before presenting. A missing or ambiguous verse blocks adding that pair.
   - If the editions number verses differently, **Link books** offers a manual chapter offset. For example, **+1** pairs primary verse 2 with secondary verse 3. Check the adjusted labels in the drawer. **Reset** returns to exact numbering.
   - Adjustments apply only to plain positive verse numbers in the chosen chapter and pair. They never cross a chapter boundary. Changing a book link clears that book’s offsets. A favorite with a different saved pairing will prompt you to check the links.
5. **Add** creates an editable show without changing live output. **Add & present** also takes the first slide live if output is unlocked. Each paired slide has two text boxes with the original wording, local reference and edition name. Long verses can span slides. The shorter translation's final part remains on screen until both versions reach the next verse.

## Return to a passage

- Choose **★ Save** to store a selection as a favorite. Choose **★ Remove** on a saved selection to remove it. Favorites can store up to 256 passages.
- **History** shows the last 100 distinct passages added to a project, newest first. Selecting any saved passage reopens its editions for review. It has no effect on live output. You can remove individual entries or clear the history.
- The local profile's `scripture/readings.json` stores edition names, references, book links and the last pair. It does not copy verse bodies. Keep the original editions installed. If references no longer match, check the book links or reinstall the original editions. Shows already added to a project contain their own text.

## Dynamic fields

A paired show carries the primary text in `{scripture_text}` and `{scripture1_text}`. Use `{scripture2_text}` for the second translation. `{scripture_name}` lists both editions. The numbered forms, including `{scripture2_name}`, `{scripture2_book}`, `{scripture2_reference}` and `{scripture2_reference_last}`, use the selected translation. The last reference appears only on the last slide. These fields use the generated passage data. Editing a text box later does not rewrite the stored passage data.

This drawer displays up to two local versions at once. It does not access online Bible services, remap verse numbering automatically, or transfer licensing rights.
