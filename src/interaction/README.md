# Polls, surveys and quizzes

## Prepare a question

Open **View → Interactions → New interaction**. Enter a name and question. For one choice or checkboxes, type one option per line. Prefix each correct choice with an asterisk, or leave all unmarked for a poll. Text and number questions accept an optional correct answer. A heading only displays information. Use **Add question** to continue and **Save** to update the project. The editor supports up to 128 prompts.

Choose fixed points, decreasing points by correct reply order, or a speed-based score. **More options** controls the starting points, participant names, automatic timing and simultaneous questions. Use 0 seconds for unlimited time. With a time limit, reaching the deadline stops replies. Leave delays blank for operator control. With all questions open at once the timer is disabled.

Choose a field in **Copy field** and paste it into a text box on a slide, overlay or stage layout. For example, use `{interaction_question?Waiting for the host}` and `{interaction_input_options#1}`. Use `#2` for the second entry. Without an index a list displays all entries. Public fields follow the current host session across shows.

## Host

**Host** prepares a private rehearsal. Use **Begin** to put the current question on linked fields. The participant count, timer, question and options can appear immediately. **Close and review** stops replies and shows results privately. Check names and free text carefully. **Publish results** exposes the names, responses, correct answer, option percentages and leaderboard through matching fields in any open show. **Hide results** hides those fields again. Advancing to another question requires a fresh review before publishing new results.

**Invite participants** starts a separate LAN session only after a second confirmation. Participants receive the questions, choices, timer and their own score. The invitation cannot control playback. **Stop LAN** or output lock disconnects participants. **End session** discards responses and points. **Clear all** also ends the session. Question definitions are saved in the project. New participant and connection data are kept in memory and excluded from exports.

## Join

Use another computer running this native app on the same trusted private IPv4 network. Select **View → Interactions → Join on LAN**, paste the invitation from the host and enter a name. Verify the destination before connecting. Select choices or enter a response and press **Submit**. Stay on this page until the host finishes. Leaving and joining again creates a new participant.

This native protocol uses a per-session invitation and per-participant identifier. Traffic is unencrypted, so use a trusted LAN and avoid sensitive information. The invitation may remain on your clipboard. The upstream hosted interaction service and its browser clients are incompatible with this protocol. No public relay or web runtime is used.

## Verification and limits

`cargo test --locked interaction::` covers scoring, deadlines, response privacy, project preservation, message bounds and real loopback sessions. The desktop exercise edits and hosts a quiz, checks private and public results, hides them, ends the session and removes the exercise. The model accepts up to 500 participants with a 4 MiB response budget. The server processes at most 32 simultaneous connections. These are defensive limits. Capacity under real audience load still needs measurement.
