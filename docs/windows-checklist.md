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

- [ ] Ask the agent for `$E = mc^2$` in a sentence and `$$\sum_{i=1}^n \text{가격}_i$$` on its own line. Both are sharp at
      100 % and 150 % scaling, the first stands on the line of the text behind a space (Wine drops it), and the Hangul is
      there.

## Appearance

- [ ] Settings, Appearance: rest the pointer on some themes, choose one, choose an accent. Nothing flickers, and the title
      bar goes along. After a restart the window has these colours from its first moment on.
- [ ] Color mode Auto: switch Windows between light and dark while the app is open.
- [ ] Search the Marketplace for `dracula` and install a theme. Open a theme file with the file dialog.
- [ ] Chat font: `Malgun Gothic` and `맑은 고딕` are the same font. The default brings Pretendard back.

## Plugins

- [ ] Open the catalogue and scroll from top to bottom with the wheel, the touchpad and Page Down. It never stalls.
- [ ] Search with Korean input. The list follows each syllable.
- [ ] Install a plugin from its address, go to a chat at once and type. The note about the result does not take the keys
      away.
- [ ] Switch a plugin on that needs a restart of the gateway, and restart it from the page. The chats are back afterwards.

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

## Local plugin screens

- [ ] Run the Hello Runtime and Radio checks in [testing.md](testing.md). Neither starts a console or a second window.
- [ ] End a test worker. The chat stays usable and the plugin stays stopped until Start again.
- [ ] Close the app. Task Manager shows no plugin workers. The original desktop folder is untouched.
- [ ] Open Plugins with Ctrl+Shift+P and commands with Ctrl+Shift+J. Toggle the theme with Ctrl+Shift+X.
- [ ] With a sheet of Gallery open in a narrow window, open Plugins. The switches are not covered. Click a link in a plugin's
      text: the app shows the address and asks before the browser opens.
- [ ] With the Board fixture enabled, try Ctrl+Alt+D during Korean composition and again after committing the text.
      Only the second press opens Details. Check that closing the sheet returns to the same chat.
- [ ] In the text field of the Gallery fixture, compose 한글 slowly and quickly. No letter is lost or doubled, although the
      plugin writes back every change. In Planner, type a task in Korean and press Enter during the last syllable: the task has
      it, and the field is empty.
- [ ] Open the card of Planner in the strip at the lower edge, the menu of a task with the right button, and the dialog of
      Gallery. Each closes with Escape and with a click beside it. The next Escape leaves the page.
- [ ] Gallery at 100, 150 and 200 % scaling: letters, icons and shapes are sharp.
- [ ] Without `HERMES_HOME`, plugins in `%LOCALAPPDATA%\hermes\desktop-plugins` of the full app are listed, switched off.
- [ ] With twelve plugins on, press Rescan screens three times. All twelve run again within a few seconds.
- [ ] Leave the Chart fixture and a plugin with a live chart open for ten minutes. The memory of the app does not grow.
- [ ] Store something in a plugin and close the window at once. After a new start it is still there.
- [ ] Review a catalogue screen, then cancel. Check that no files appeared under desktop-plugins. Accept once,
      restart and remove it. For an entry whose file has another id the question names it. The gateway installation is unaffected.
