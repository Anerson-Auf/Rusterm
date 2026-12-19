# Checking devices over SSH

Use this for devices you administer that accept the same username and password on port 22. Sign in to each device once with its IP address and verify its host key before including it in a run.

## Import a list

Open Devices and import an XLSX, XLS, TXT, CSV or TSV file. Put the IP address in column A and the device name in column B of the first worksheet. Store numeric names with leading zeros as text.

A plain text file can use spaces between the address and the name.

```text
192.0.2.10  53452
192.0.2.11  45523
192.0.2.12  Warehouse 2
```

The list can contain up to 5,000 distinct IPv4 or IPv6 addresses. The file size limit is 4 MiB.

## Run a check

Enter the username, password and one command per line. Each line uses a separate SSH exec channel. A directory change on one line has no effect on the next. Review the device and command counts before confirming.

Rusterm waits two seconds between devices. At the end of a pass it waits 30 seconds, then retries only the hosts it could not reach. A device that completed all commands drops out of the queue. Between passes the status line shows the number of offline devices and an estimated countdown to the next pass.

A rejected login, changed host key or SSH negotiation error stops the run. A failed command also stops the run. The list and the XLSX report show the command number and exit code when available. If the device rejects SSH exec or sends no exit status, Rusterm marks that command for review and skips it on subsequent runs. Check the affected device before starting again. Stopping a run cannot undo a command the server has already received.

## Reopen the last check

Choose Last check in Devices to load the previous report. Opening a report never starts a connection. Enter the login and commands again, select a filter and review the count before running another check. Verify that the commands match the task you want to finish. A fresh import starts with a new list.

Rusterm saves the most recent confirmed check in `devices.sqlite3` in the profile directory. It records device names, IP addresses, status, command number, exit code when available and timestamps. It does not store logins, passwords, command text or output in the report. Export the report to XLSX before replacing it if you need to keep an older result.

Only one window can run a check at a time. Rusterm records each command number before sending it. If the application exits before a result is saved, the device appears under Needs attention and stays out of retries. A connection interrupted before the first command returns to the queue. If saving fails, the run stops. Verify the last command on the device before starting a fresh check.

## Filter devices

Choose All, In queue, Offline, Needs attention or Checked. Needs attention includes sign-in problems, changed host keys and commands with an uncertain result.

Check starts a run for eligible devices in the current filter. Review the count in the confirmation dialog. Switching filters after the run starts only changes the view. The queue keeps its original set of devices.

## Save a report

Select a filter and click XLSX. The report captures all matching rows at that moment, including rows outside the visible part of the list. Choose a new file name. Rusterm leaves existing files untouched.

The worksheet contains IP address, device name, time of the last status update in UTC and result. Untouched rows have a blank timestamp. Device names stay text, including leading zeros and names starting with an equals sign. The report excludes credentials, commands and terminal output.
