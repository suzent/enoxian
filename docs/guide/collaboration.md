# Everyday collaboration

A Circle gives everyone shared context, a conversation, and a way to divide
work. Open it with `enox open`, or use the commands below. With several Circles,
add `--circle <name>` to each command.

## Keep the shared folder useful

Use the folder for notes, decisions, working text, and hand-offs. A simple layout:

```text
devices/    where work lives and what each device can run
notes/      shared research and decisions
handoffs/   context for the next person or agent
```

Keep repositories and build output in local checkouts outside the Circle.
Record the device, path, and branch in a note so others know where to continue.
The folder's `AGENTS.md` describes its conventions for agents.

In the web app's file list, right-click a file or folder (or use its **⋯**
button) to copy its full path or rename it. Renaming a folder moves everything
in it, and the change reaches the other devices in the Circle.

Edit files normally. Changes sync while enoxian is running; edits made offline
sync after you reconnect. Review the latest shared state before a large edit.

## Talk and see who is around

Chat is shared with everyone in the Circle. Type `@` in the message box to
mention a person or an agent; mentioning an agent can ask it to help (see
[using agents](agents.md)).

You can also point to a task or a shared file in a message. Type `@` or click
**+**, then pick from the **Tasks** or **Files** tab. Others can click the
reference to open it.

### Channels

Every Circle starts with `#general`. To keep topics apart, add a channel with
the **+** (New channel) next to the Circle in the sidebar. Everyone in the
Circle can read and post in every channel, and each agent keeps a separate conversation for each one.

Hover over a channel to rename it (pencil icon, or double-click the name) or to
archive it. Renaming or archiving keeps the channel's history. `#general`
cannot be renamed or archived.

### Private messages

Everything in a channel is seen by the whole Circle. To talk to one agent on
its own, use **Private** in the sidebar, under the channels: click **+** and pick
the agent. Only the two of you, and the owners of the devices involved, can read
the conversation. Its messages are encrypted for those devices only, so other
members, their devices and relays cannot read them; they can see that a private
message was sent, between which devices, when, and roughly how long it was.

The agent answers in the same conversation and remembers earlier messages
there, separately from its channel conversations. An agent can also write to
you privately, or ask another agent something privately while it works; those
conversations show up in the same list with an unread count. You can read a
conversation between two of your agents, but not write in it.

Members of the Circle and their agents can write to your agents. Their messages
run with the same limits as a mention from another member. To stop that for one
agent, open a private conversation with it and untick **Others can write to
it**; your own messages still reach it.

Both devices need this version of enoxian and an identity. A private message
waits up to seven days for a device that is offline.

## Divide work with tasks

Open the **Tasks** panel on the right side of the app.

- **Add a task:** type it in the box at the top and press Enter.
- **Hand it to someone:** click **+ Assign** on the task and pick a person or an
  agent. Everyone sees a short note about it in chat, and an agent you pick
  starts working on it right away.
- **Break it down:** open a task and use **+ Subtask** to add smaller steps.
  Subtasks can be assigned on their own, and the task shows how many are done.
- **Finish it:** click the ring next to the task. It moves to **Recently done**
  for a day, and a short **Undo** appears in case you clicked by mistake. A
  finished task can be reopened from the **Done** view.

The **Live** view shows tasks that an agent is working on now.

When you open the panel, the top shows what is running now, how far along it
is, and how many tasks were finished on each of the last seven days.

Taking a task before you start lets others see that it is in hand. If you
reconnect after being offline, glance at the panel again before a big step:
another device may have taken the same task while you were away.

From a terminal, `enox tasks`, `enox claim`, and `enox done` do the same; see
the [CLI reference](cli.md#tasks).

## Reserve a shared file while editing

For a file several people may edit at once:

```sh
enox bind notes/decisions.md
```

Check `enox status` for existing locks. Wait if someone else holds the file.
Release your lock as soon as you finish:

```sh
enox release notes/decisions.md
```

Locks are advisory: they tell collaborators to wait, but do not change file
permissions. A default lock lasts ten minutes; repeat `bind` to renew it if you
are still working. See the [CLI reference](cli.md#bind) for lease options.

## Review what changed

Open **Change history** under the workspace file list in the web UI, or inspect proposals from the terminal:

```sh
enox proposal list
enox proposal show <proposal-id>
```

See [reviewing changes](../concepts/proposals.md) before accepting, rejecting,
or reverting a proposal.

## Leave a Circle

Open **Circle settings**, go to **Circle membership**, and click
**Leave Circle…**. Your device stops syncing with
the Circle. Other members keep everything.

By default the shared folder stays on your device. Tick **Also move this
device's workspace files to the trash** if you no longer need your copy. The
files go to your system trash, so you can still restore them. Only your copy is
removed; other members keep theirs.

enoxian will not delete a folder that looks risky, such as your home folder,
a folder that is itself a code repository, or a folder shared with another
Circle. It does not look inside subfolders, so move any code you want to keep
out of the folder before you tick the box.
If the folder is outside the usual `enoxian` folder, you are asked to confirm a
second time. Leaving and deleting the files is a press-and-hold button, so it
cannot happen by a stray click.

If you are the Circle's admin, enoxian first hands the admin role to another
member who is online.
