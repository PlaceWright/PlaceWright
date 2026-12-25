# Chat

Part of the [feature index](index.md). How it works is in the [design](../design/chat.md), and [the interaction place](../interaction-place.md) has a channel, a command and a part that speaks. The window, the bar and the bubbles are drawn as Studio's look, on the native client and in the browser.

**No binding** means the engine does it and Luau cannot yet reach it.

## `TextChatService`

| Member | Status | Note |
|---|---|---|
| `ChatVersion` | Built | `LegacyChatService` gets this chat too, unless `Chat.LoadDefaultChat` is off |
| `CreateDefaultTextChannels` | Built | `RBXGeneral`, `RBXSystem`, a `RBXTeam` for each team that has players, and a `RBXWhisper` for each pair |
| `CreateDefaultCommands` | Built | `/help`, `/w`, `/t`, `/mute`, `/unmute`, `/clear`, `/emote`, `/version` and `/console`; `/emote` plays nothing yet, and there is no console |
| `ChatTranslationEnabled` | Platform | `Translation` is empty |
| `SendingMessage`, `MessageReceived`, `BubbleDisplayed` | Partial | No binding |
| `OnIncomingMessage`, `OnBubbleAdded`, `OnChatWindowAdded` | Partial | No binding |
| `DisplayBubble` | Partial | No binding |
| `CanUserChatAsync`, `CanUsersChatAsync`, `CanUsersDirectChatAsync`, `GetChatGroupsAsync` | Partial | No binding. Everyone may chat with everyone |

## Channels, sources and commands

| Member | Status | Note |
|---|---|---|
| `TextChannel.AddPlayersOnJoin` | Built | |
| `TextChannel:SendAsync`, `DisplaySystemMessage`, `AddUserAsync`, `SetDirectChatRequester` | Partial | No binding |
| `TextChannel.OnIncomingMessage`, `ShouldDeliverCallback`, `MessageReceived` | Partial | No binding |
| `TextChannel.DirectChatRequester` | Built | |
| `TextSource.UserId`, `CanSend` | Built | |
| `TextChatCommand`: `PrimaryAlias`, `SecondaryAlias`, `MatchMode`, `Enabled`, `AutocompleteVisible`, `DeliverMessage` | Built | |
| `TextChatCommand.Triggered` | Partial | No binding |

## Messages

| Member | Status | Note |
|---|---|---|
| `TextChatMessage`: `MessageId`, `Text`, `PrefixText`, `Metadata`, `Status`, `TextChannel`, `TextSource`, `Timestamp` | Built | `Translation` is always empty |
| `Status` | Built | `Sending`, `Success`, `Floodchecked`, `InvalidPrivacySettings`, `InvalidTextChannelPermissions`, `MessageTooLong` and the rest that have a cause here |
| `ChatWindowMessageProperties`, `BubbleChatMessageProperties`, `TextChatMessageProperties` | Built | With a `UIGradient` in them |
| `ChatWindowConfiguration:DeriveNewMessageProperties` | Partial | No binding |
| The text filter | Partial | The server asks what it is given once for each message; it is given the game's filter by a binding |

## The window, the bar and the bubbles

| Member | Status | Note |
|---|---|---|
| Every property of `ChatWindowConfiguration`, `ChatInputBarConfiguration`, `ChannelTabsConfiguration` and `BubbleChatConfiguration` | Built | `BubbleChatConfiguration`'s `UICorner`, `UIPadding`, `UIGradient` and `ImageLabel` too |
| `ChatInputBarConfiguration.TextBox`, `TargetTextChannel` | Built | A text box of the place's own sends what is typed in it |
| `TextChannelWindow` | Built | A window of the place's own for one channel |
| Suggestions | Built | Of commands and of players. None of emoji |
| The button in the top bar | Built | With a mark for what is not read |
| `SetCoreGuiEnabled` with `Chat`, `SetCore("ChatActive")` | Partial | No binding |

## `Chat` and `Player`

| Member | Status | Note |
|---|---|---|
| `Player.Chatted` | Built | On the server and on the client of who speaks |
| `Chat:Chat`, `Chat.Chatted` | Partial | No binding |
| `Chat.LoadDefaultChat` | Built | |
| `Chat.BubbleChatEnabled`, `SetBubbleChatSettings`, `RegisterChatCallback`, `InvokeChatCallback`, `Player.BubbleChat`, `Player.ClassicChat` | Not built | Of the legacy chat, which Roblox has taken away |
