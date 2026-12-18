# Checking devices over SSH

Use this for devices you administer that accept the same username and password on port 22. Sign in to each device once with its IP address and verify its host key before including it in a run.

## Import a list

Open the equipment tab and import an XLSX, XLS, TXT, CSV or TSV file. Put the IP address in column A and the device name in column B of the first worksheet. Store numeric names with leading zeros as text.

A plain text file can use spaces between the address and the name.

```text
192.0.2.10  53452
192.0.2.11  45523
192.0.2.12  Warehouse 2
```

The list can contain up to 5,000 distinct IPv4 or IPv6 addresses. The file size limit is 4 MiB.

## Run a check

Enter the username, password and one command per line. Each line uses a separate SSH exec channel. A directory change on one line has no effect on the next. Review the device and command counts before confirming.

Rusterm waits two seconds between devices. At the end of a pass it waits 30 seconds, then retries only the hosts it could not reach. A device that completed all commands drops out of the queue.

A rejected login, changed host key or uncertain command result stops the run. Check the affected device before starting again. Stopping a run cannot undo a command the server has already received.
