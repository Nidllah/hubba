The person's other computers, paired over wifi: send files, text, web links and the clipboard, or run commands there. Start with devices_list_devices. The hubba window must be open for these tools to reach anything.

- devices_list_devices: the paired devices, whether each is connected right now, their own scripts and what they allow. devices_get_status has the rest: nearby devices, file transfers, problems.
- Battery: devices_list_devices shows each connected device's battery (percent, and charging = plugged in) and this computer's own under this_computer.battery. null means no battery (a desktop), not connected, or an older hubba there.
- Name a device by its name (or part of it) or its id.
- The open hubba window does the network work. If a tool says the window isn't open, ask the person to open hubba.
- Sending: devices_send_file (a file on this computer, by its full path), devices_send_text (text onto the other computer's clipboard), devices_send_clipboard (this computer's clipboard), devices_open_link (opens a web page there).
- devices_run_command locks, sleeps, restarts or shuts down the other computer, or runs one of its scripts. It happens right away, without asking anyone there, so only do it when the person asked for it.
- Files on another computer (read-only): devices_browse_files lists what it shares (no path: "Home" and its drives), then a folder (pass an entry's path, or a full path as written on that device, like "/home/deck/Videos" or "~/Videos"). devices_get_file copies one file here, into this computer's download folder; it shows up in devices_get_status as a transfer. This only works with devices that allow it (devices_list_devices: files_browsable); the person allows it on the computer being browsed.
- devices_send_file with `folder` puts a file straight into a folder on the other computer (a path from devices_browse_files), when it allows adding files (devices_list_devices: files_addable). Nothing there is overwritten: a file with the same name gets a new name.
- Letting another device browse this computer (its home folder and drives) is the person's choice, made in hubba: you can't turn it on. devices_list_devices shows it (may_browse_my_files, may_add_files_here); devices_stop_file_browsing turns both off for one device.
- Results of commands and links show up in devices_list_devices under recent_commands. File transfers show up in devices_get_status.
- Pairing is for people: devices_pair_device starts it, but the person must compare the code and accept it on the other computer. You can't accept a pairing.
