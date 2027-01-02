# Deleting a player's account

Your players can delete their account themselves. It is in every hosted game, with nothing for you to turn on. Google Play asks for it of every game whose players have accounts, and the law does in many countries.

## How a player does it

- **In the game:** open the menu at the top left and choose **Delete account**, beside their name. They log in once more, which shows that the account is theirs, and confirm.
- **Without the game:** open `https://<your host>:<port>/delete-account`, log in and confirm. A guest has no login to give there, so a guest does it in the game.
- **If they cannot log in,** they write to you, at the `contact` of your [project file](project-file.md#store-page). Ask something that shows the account is theirs, then open the [admin panel](admin-panel.md), find them under **Players** and choose **Delete account**.

It is done at once, and nobody can undo it. A player who is in the game is put out of it. What the game saved for them is erased in the next minutes.

A game with no server and no login screen has no accounts. Its players clear the game's data on their device, as your privacy policy tells them. One who has a [subscription](purchases.md#in-the-single-player-game) cancels it first.

## What you have to do

1. **See what your scripts save about players,** [below](#saved-data-about-players). This is the one thing PlaceWright may not find all of.
2. **With Google Login,** add `https://<your host>:<port>/delete-account` to the **Authorised redirect URIs** of your **Web application** client, beside the [game's own address](login.md#setting-up-google-login). Without it, nobody can log in on that page with Google.
3. **If you hide the menu** with `hide-core-menu`, players have the page on your server alone, and guests have to write to you. Google wants a way in the game too, so show the menu or tell players in your own where to go.
4. **If your scripts send something about players to other services** with `HttpService`, delete it there yourself.
5. **Write your [privacy policy](android.md#your-games-page) anew** if you made it with an older PlaceWright. The wizard tells you.

In Google Play's form **Data safety**, give the address of that page as the **Delete account URL**. The wizard shows it in the stage **Go public**.

## Saved data about players

Your scripts choose what each entry in a data store is called. PlaceWright reads them, and finds names made with a player's number:

```lua
local coins = DataStoreService:GetDataStore("Coins")
coins:SetAsync("player-" .. player.UserId, 100)   -- found
coins:SetAsync(player.Name, 100)                  -- not found: a name is no number
```

See what it found in the wizard, at the end of the stage **Privacy policy**, or with `placewright-cli check placewright.toml`:

```text
erased with a player's account: the key `player-{UserId}` of the store `Coins`
saves under a key that cannot be told: ServerScriptService.Main:3: SetAsync
```

Look at each line that **cannot be told**. If what it saves is about one player, do one of these:

- Write its name in the [project file](project-file.md#player-data), with `{UserId}` where the player's number is:

  ```toml
  [[player-data]]
  store = "Coins"
  key = "slot1-{UserId}"
  ```

- Give the player's number as you save it. What is about that player alone is then erased with them: `store:SetAsync(key, value, {player.UserId})`.
- Make the name with `player.UserId` instead. Names of players can change, so that is better in any case.

A name that is random, or made of a player's name, cannot be written down. Use the second way for those.

Build the game again and replace the server after a change.

**What may be left.** An entry that only has the number somewhere in its name, or that is about several players, is not erased by itself. In the admin panel, **Players** lists who was deleted in the last 35 days and how many such entries are left. Open them, look, and choose **Erase** for what is about that player.

## What is kept, and why

| What | For how long | Why |
|---|---|---|
| The player's number, and nothing else | 35 days | To look again for what was saved late |
| Sales, with the number and no name | 2 years from the sale | Refunds, and your accounts |
| That a banned player is banned: a scrambled form of their login | Until the ban ends | Deleting the account would end the ban otherwise |
| The address banned with them | 30 days from the ban at most | The same |
| The server's log | 14 days | To find faults |
| What you did in the admin panel, without their name | 90 days | To see who did what |

Your privacy policy says all this. Your own backups are yours to delete: an old `save` folder put back brings deleted players back.

A subscription is cancelled at PayPal or Google Play, and its record is then erased. If they cannot be reached the server tries again every 10 minutes, and its log names the subscription, which you can also cancel there yourself.

If an order was paid and not given when its player deleted the account, **Purchases** lists it as declined, so that you can give the money back at the payment provider.

## On several machines

With [one database](hosting.md#several-machines) for all, there is nothing more to do. Where each machine keeps its own `save` folder, each erases its own, also one that was off and comes back within 35 days. A machine that stays away for longer keeps what it has: delete its `save` folder.
