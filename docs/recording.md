# Terminal transcripts

Open the command palette in a connected terminal, choose Record terminal output and confirm. Only output received after confirmation enters the transcript. A server may echo typed commands, passwords or other sensitive values. Stop before working with secrets.

Stop freezes the transcript. Save text stops recording and writes a new UTF-8 .txt file without terminal color sequences. Existing files are left untouched. If you cancel the file picker, you can retry. The saved file is plain text. Choose a private directory and remove it when finished.

Collection stops at 4 MiB. Rusterm discards the in-memory transcript 15 minutes after you start, when you close the tab or when you reconnect. Disconnect stops collection. Saved files stay where you put them.
