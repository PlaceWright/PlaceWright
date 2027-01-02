# Chat

Part of the [feature index](index.md). How it works is in the [design](../design/chat.md), and [the interaction place](../interaction-place.md) has a channel, a command and a part that speaks. The window, the bar and the bubbles are drawn as Studio's look, on the native client and in the browser.

## `TextChatService`

| Member | Status | Note |
|---|---|---|
| `ChatVersion` | Built | `LegacyChatService`, which is what a place file that names none has, gets this chat too, closed at first and looking as [the older one](../design/chat.md#the-older-chat), unless `Chat.LoadDefaultChat` is off |
| `CreateDefaultTextChannels` | Built | `RBXGeneral`, `RBXSystem`, a `RBXTeam` for each team that has players, and a `RBXWhisper` for each pair |
| `CreateDefaultCommands` | Built | `/help`, `/w`, `/t`, `/mute`, `/unmute`, `/clear`, `/emote`, `/version` and `/console`; `/emote` plays [the usual emotes](../design/client-scripts.md#emotes) and those of the character's `HumanoidDescription`, and there is no console |
| `ChatTranslationEnabled` | Platform | `Translation` is empty |
| `SendingMessage`, `MessageReceived`, `BubbleDisplayed` | Built | |
| `OnIncomingMessage`, `OnBubbleAdded`, `OnChatWindowAdded` | Built | Set on the client |
| `DisplayBubble` | Built | |
| `CanUserChatAsync`, `CanUsersChatAsync`, `CanUsersDirectChatAsync`, `GetChatGroupsAsync` | Built | Everyone who is here may chat with everyone, and all are in one group |

## Channels, sources and commands

| Member | Status | Note |
|---|---|---|
| `TextChannel.AddPlayersOnJoin` | Built | |
| `TextChannel:SendAsync`, `DisplaySystemMessage`, `AddUserAsync`, `SetDirectChatRequester` | Built | |
| `TextChannel.OnIncomingMessage`, `ShouldDeliverCallback`, `MessageReceived` | Built | |
| `TextChannel.DirectChatRequester` | Built | |
| `TextSource.UserId`, `CanSend` | Built | |
| `TextChatCommand`: `PrimaryAlias`, `SecondaryAlias`, `MatchMode`, `Enabled`, `AutocompleteVisible`, `DeliverMessage` | Built | |
| `TextChatCommand.Triggered` | Built | |

## Messages

| Member | Status | Note |
|---|---|---|
| `TextChatMessage`: `MessageId`, `Text`, `PrefixText`, `Metadata`, `Status`, `TextChannel`, `TextSource`, `Timestamp` | Built | `Translation` is always empty. A script reads them and sets none |
| `Status` | Built | `Sending`, `Success`, `Floodchecked`, `InvalidPrivacySettings`, `InvalidTextChannelPermissions`, `MessageTooLong` and the rest that have a cause here |
| `ChatWindowMessageProperties`, `BubbleChatMessageProperties`, `TextChatMessageProperties` | Built | With a `UIGradient` in them |
| `ChatWindowConfiguration:DeriveNewMessageProperties` | Built | |
| The text filter | Built | The server asks [the game's own](../design/web-services.md#filtering) once for each message |

## The window, the bar and the bubbles

| Member | Status | Note |
|---|---|---|
| Every property of `ChatWindowConfiguration`, `ChatInputBarConfiguration`, `ChannelTabsConfiguration` and `BubbleChatConfiguration` | Built | `BubbleChatConfiguration`'s `UICorner`, `UIPadding`, `UIGradient` and `ImageLabel` too |
| `ChatInputBarConfiguration.TextBox`, `TargetTextChannel` | Built | A text box of the place's own sends what is typed in it |
| `TextChannelWindow` | Built | A window of the place's own for one channel |
| Suggestions | Built | Of commands and of players. None of emoji |
| The button in the top bar | Built | With a mark for what is not read |
| `SetCoreGuiEnabled` with `Chat`, `SetCore("ChatActive")` | Built | Neither does anything in [a game without a chat](../design/chat.md#a-game-without-a-chat) |
| `SetCore("ChatMakeSystemMessage")` | Built | A line in `RBXSystem` with the colour, font and size given |

## `Chat` and `Player`

| Member | Status | Note |
|---|---|---|
| `Player.Chatted` | Built | On the server and on the client of who speaks |
| `Chat:Chat`, `Chat.Chatted` | Built | |
| `Chat:CanUserChatAsync`, `CanUsersChatAsync`, `FilterStringAsync`, `FilterStringForBroadcast`, `FilterStringForPlayerAsync` | Built | On the server, but for the first |
| `Chat.LoadDefaultChat` | Built | |
| `Chat.BubbleChatEnabled` | Built | Whether there are bubbles in a place with `LegacyChatService`; it says nothing in another |
| `Chat:SetBubbleChatSettings` | Built | Sets what `BubbleChatConfiguration` has under the same names, with its `UICorner` and `UIPadding` |
| `Chat:RegisterChatCallback`, `InvokeChatCallback` | Built | For a chat system the place brings. The chat here asks none of them, as Roblox's newer one does not |

## The classes behind them

`TextChatConfigurations` is what each configuration is, for `IsA`.
