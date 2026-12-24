# Windows checklist

To go through by hand on a real PC before a release. CI covers installing, starting and removing.

## Text and input

- [ ] Korean input: with the last syllable of `안녕` still underlined, send with the mouse and go on typing. Nothing of the
      old syllable appears in the next message. The same after changing the chat and after closing a dialog.
- [ ] In the same state press Enter, Shift+Enter and Ctrl+Enter. No syllable is lost or doubled.
- [ ] Type one syllable into an empty box. The send button lights up before the syllable is finished.
- [ ] Paste from the Snipping Tool, KakaoTalk, Excel, a browser and Explorer. A picture is attached once and looks right.

## Chats

- [ ] Ask the agent to write `[file](file:///C:/Windows/System32/calc.exe)` and click it. Nothing starts; the address is
      shown.
- [ ] Two questions in one card: Enter in the first goes to the second.
- [ ] Send a message during a long answer and switch the network off at once. The message stays on the screen and says that
      it may have arrived.
- [ ] Switch the network off, send, close the window, start again. The message is still there and can be sent once.
- [ ] During an answer right-click a chat in the list and press Escape. The menu closes and the answer goes on.
- [ ] Ask the agent for a file with a Korean name and spaces, and click its chip. The Windows dialog starts in Downloads
      with that name. Cancel: nothing happens. Save: the file is complete, nothing opens, and no `.part` file is left.
- [ ] Save it again over the first one, and once more while that one is open in Excel or Word. The first replaces it; the
      second says that it was not saved and leaves the old file as it was.
- [ ] Click a picture in an answer. It opens large, and Escape closes it.

## Windows itself

- [ ] Settings, test notification: dismiss it and send another. Both appear with the icon. A click opens the right chat.
- [ ] Open a Telegram chat here, go to another chat and let the first one ask for an approval. A notification appears, and
      a click opens that chat.
- [ ] Close the app and double-click its icon twice at once. One window opens, with the last draft.
- [ ] Sleep for a minute, change the network, restart the server. Nothing is missing or doubled afterwards.
- [ ] Two monitors with different scaling: the window comes back where it was. Also after closing it maximised and
      minimised.
- [ ] Sign in with the browser. The browser page says that it is done. The next day you are still signed in.
- [ ] Log off with a draft in the box. It is there after the next start.
- [ ] Install over a running copy: the installer says so, and Retry works after closing it.
- [ ] Remove it: "No" keeps `%APPDATA%\HermesLightNative`, "Yes" deletes it. The official desktop app is not affected.
