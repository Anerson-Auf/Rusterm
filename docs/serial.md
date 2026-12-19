# Serial console

Open the command palette and search for UART. Enter the port name or use Refresh to list serial devices. Windows accepts names such as COM12. On Unix choose a detected device in /dev.

Set the baud rate and click the framing and flow control buttons to cycle through options. The defaults are 115200 baud, 8 data bits, no parity, one stop bit and no flow control. Match these values to the device before connecting.

Connect opens a terminal tab. Serial input goes straight to the device. Resizing sends no bytes. Close the tab to release the port. Duplicate and Reopen show the configuration again for confirmation. Serial tabs cannot be saved as local shells. Close them before saving a workspace.
