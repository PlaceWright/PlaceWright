# Android and Google Play

PlaceWright makes your game into an Android app, for the single-player game and for the client of a hosted one. You can hand out the APK yourself, or publish on Google Play, which has [test stages](#publish-on-google-play) to take your game through before everybody gets it.

Players use touch, or a gamepad by Bluetooth or USB, as on a computer. To copy or paste in a text box, the chat or the login, they hold a finger on the text. Emoji show as they do in the phone's other apps.

The build packs your images in a form that phones read straight away, so a game with many large ones needs far less memory. It makes the build a little longer, and the APK a little larger than the Windows game's pack.

Players can also open a [hosted game](hosting.md#browser-players) in their phone's browser, with nothing to install.

## Make the files

Tick Android in the [wizard](wizard.md)'s **Outputs** step. Its **Android** step then suggests app ids and leads you through the rest of this page. Or add this to your [project file](project-file.md#android), with app ids of your own. Then build:

```toml
[outputs]
standalone-android = true     # the single-player game

[android]
standalone-app-id = "com.studio.mygame"
build-number = 1
```

An app id can never change once the game is published, so choose it with care. For the client of a hosted game, use `client-android` and `client-app-id`.

The build makes an APK and an AAB in [`build/android`](outputs.md#android), already signed. You need no Android tools and no account.

## Back up the key

The first build makes your signing key in `android-key`, beside the project file. Copy that folder somewhere safe, such as a password manager or a drive you keep offline, before you give the game to anyone.

- **Lose it,** and nobody who installed your APK can update. They must remove the game, and their saves with it, and install it anew.
- **Leak it,** and others can sign an update as you. Never put it in a public repository.

## Put the APK on a phone

Copy the `.apk` to the phone and open it there. Android asks you to allow installs from the app you opened it with. To install from a computer, use Google's [`adb`](https://developer.android.com/tools/adb): `adb install <file>.apk`.

### Google's developer verification

Google is bringing in [developer verification](https://developer.android.com/developer-verification) for apps installed from outside Google Play. It starts with some stores in Brazil, Indonesia, Singapore and Thailand, and Google says it will cover all apps everywhere in 2027. An app must then be registered by a developer whose identity Google has checked. Otherwise a player has to go through [a one-time setup with a day's wait](https://developer.android.com/developer-verification/guides/faq) before they can install or update it.

| You hand out | Register in |
|---|---|
| On Google Play, and elsewhere too | The [Play Console](https://developer.android.com/developer-verification/guides/google-play-console) |
| Only outside Google Play | The [Android Developer Console](https://developer.android.com/developer-verification/guides/android-developer-console), for a fee of $25 |
| To 50 devices at most | A free [limited distribution account](https://developer.android.com/developer-verification/guides/limited-distribution) |

You register the app id and the key it is signed with, so a lost key cannot be registered. The console asks for the key's SHA-256 fingerprint, which `placewright-cli check` shows. For an app id that is already in use outside Play it may also ask for an APK with a text of its own inside, which PlaceWright cannot make yet. Installing with `adb` needs none of this.

## When a player leaves the app

A phone can end an app at any time after its player has left it, so save as the game goes on.

- **A single-player game stands still.** Its clocks, physics and sound stop, and what it has asked `DataStoreService` to save is written to the phone. It goes on when the player comes back.
- **`PlayerRemoving` and `BindToClose` do not run then,** since the player may come straight back. They run when the player chooses Leave in the menu. A game that saves only in those loses what came after its last save if Android ends the app.
- **The client of a hosted game stays connected** while Android lets it run. If the connection is lost, the player is told and can try again.

## When the phone changes its network

This is for the client of a hosted game:

| What happens | Over UDP, the usual way | Over a WebSocket, where UDP does not get through |
|---|---|---|
| Wi-Fi to mobile data, or back | The game goes on | The player is told that the connection was lost, and **Retry** joins again |
| No network for less than 10 seconds | The game goes on | The game goes on after a few seconds without, on the same network |
| No network for longer | The player is told, and **Retry** joins again | The same |

So let in [UDP to your server](hosting.md#ports), and mobile players stay in the game as they move about.

## Publish on Google Play

The wizard's **Android** step leads you through all of this, and keeps what you have done. You need a [Play Console account](https://support.google.com/googleplay/android-developer/answer/6112435), which costs $25 once. Start with [internal testing](https://support.google.com/googleplay/android-developer/answer/9845334), which gives the game to up to 100 people you name:

1. In the [Play Console](https://play.google.com/console), choose [**Create app**](https://support.google.com/googleplay/android-developer/answer/9859152). Give the app id from your project file as the package name, and accept the terms of Play App Signing.
2. Open **Test and release > Testing > Internal testing**. On **Testers**, make a list of email addresses, save it, and tick it: until then nobody gets the game.
3. Make a release there and upload the `.aab`, not the `.apk`. Google takes an app's first file only this way.
4. Choose **Next**, and then the last button, which Google calls **Start rollout** or **Save and publish**.
5. Choose **Copy link** at the bottom of **Testers**. Visit the link on your phone, choose **Accept invite** and then **Download test app**. That last link may say Not found for several hours after the first release: wait, and keep trying. Send the same link to your testers, as Google sends no email.

### Upload every later version with one button

Give the wizard [a key of yours](purchases.md#the-keys) once, in the stage **Key that uploads your game**. Then:

1. Build. The wizard asks Google Play which build number is free, and takes that.
2. Choose **Upload to your testers**. They have the new version within minutes as a rule. A lost connection is gone on from, and **Stop** leaves Google Play as it was.
3. When your testers are content, and your game is public already, choose **Update the public game**. You see who has which version, choose every player or 1 in 10 at first, and confirm it.

From a script, use [`placewright-cli upload`](command-line.md#upload-to-google-play). Without a key, upload each `.aab` by hand as above, and raise `build-number` for each: Play takes each number once.

### Your game's page

Players see a page with your game's name, text and pictures before they install it, and Google wants a privacy policy for every game. The wizard makes both, in two stages of the **Android** step.

**Privacy policy:**

1. Give your name and an email address that players may write to.
2. Choose **Write my privacy policy**. It is written from what your game really does: how players log in, what it saves, what it sells, whether it has a chat. If your scripts send something to other services, say what.
3. Read it. **It is a template, not legal advice,** and you answer for what it says. If something is not so, change the file `store-page/privacy-policy/index.html` in any text editor: PlaceWright then leaves it as it is.
4. Put it on the web. [Your own server](hosting.md#your-privacy-policy) shows it by itself. If you have none, drop the folder on a free web host such as [Netlify Drop](https://app.netlify.com/drop).
5. Give its address, and choose **See whether it opens**. From the next build on, your game's menu has a row that opens it, as Google wants it in the game too.

**Your page in Google Play:**

1. Check the name, and write one sentence about your game and a description. The wizard counts the characters that Google takes. If you make both the single-player game and the client, each app needs its own name: the client's has `Online` after it until you type another. The name is also what stands under the app's icon.
2. Choose **Make the pictures for me**. It plays your game for a moment, where you do not see it, and takes screenshots, and makes the icon and a banner with the game's name. Replace any of them with your own picture: it is brought to the right size.
3. Choose **Send the page to Google Play**, then look it over in the Play Console. What you wrote there yourself, in the Play Console, stays until you say that it may be replaced.

Without the key that uploads, the same stage shows you what to copy where. From a script, use [`placewright-cli store-page`](command-line.md#make-the-page-in-google-play).

**Players delete their account themselves,** in the game's menu or on a page of your server, as Google asks. See [what that needs of you](deleting-accounts.md#what-you-have-to-do).

### Before everybody can have it

Use the test stages to play the game as your players will, installed from Play on a real phone: log in each way you offer, buy something if you sell, and come back to a saved game. [Before you release](what-works.md#before-you-release) has the whole list.

Google asks questions under **App content**: about data safety, the content rating, your players' ages and more. Only you can answer them, and the wizard's stage **Go public** shows you what to answer, from what your game does. A personal account made after 13 November 2023 must also run [a closed test](https://support.google.com/googleplay/android-developer/answer/14151465) with at least 12 testers for 14 days before Google lets the game be public.

Then choose the countries on the **Production** page, and on **Internal testing** click **Promote release** next to your build and choose **Production**. That gives everybody the build your testers have, with nothing to upload again. Google checks it first, which can take some days.

### The two keys

With [Play App Signing](https://support.google.com/googleplay/android-developer/answer/9842756), a game on Play has two keys:

| Key | Who has it | What it signs |
|---|---|---|
| The upload key | You: it is the one in `android-key` | The AAB you upload, and your APK |
| The app signing key | Google | What players install from Play |

- **Each has its own fingerprints.** The wizard's **Android** step and `placewright-cli check` show those of yours. Play's are on the **Play app signing** page of the Play Console. Where a service asks for your app's fingerprint, as [Google Login](login.md#for-android) does, give it both keys'. Play may show its own as a classical and a post-quantum key: Google says to give every fingerprint shown.
- **A copy from Play and one from your APK cannot update each other,** as their keys differ. A player who changes from one to the other loses the saves on the phone.
- **If you lose the upload key,** Google can reset it for Play. Nothing can for the APKs you gave out.
