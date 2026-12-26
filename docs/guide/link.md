# Linking your devices

Use `enox link` to add a second device under your existing user identity and
join your Circles. Install enoxian on both machines first.

## Pair the devices

On a device that already has your identity:

```sh
enox link
```

It prints a four-word code valid for two minutes. On the new device, run the
command it shows, for example:

```sh
enox link atom cargo salsa civic
```

Both screens show a six-digit confirmation number. Compare them before answering
`y` on each device. If the numbers differ, do not approve; start again.

After linking, run this on the new device:

```sh
enox start
enox identity show
enox circles
```

Each Circle applies its own admission policy, so joining can still require an
admin's approval. Your new device has its own device identity associated with
you; adding it does not require entering your recovery phrase.

By default the new device gets full control: it can link and remove devices
too. To add one that can't, pass `--preset chat` or `--preset read` on the
device showing the code.

## Add your devices to a Circle

Once your devices are linked, you don't need invite links to bring them into
a Circle. Open the Circle's members panel and click **Invite to Circle**. Under
**My devices**, each of your other devices has an **Add to Circle** button.
The device joins on its own as soon as it is online; until then it shows
"Sent", with **Undo** in case you change your mind. Circles that require an
admin's approval still ask for it.

To see all your devices, open **Global settings → Sovereign identity**. The
list shows which one is this computer, whether each is online, how many of
your Circles it is in, and what it is allowed to do.

### My constellation

At the top of your Circle list you'll find **My constellation** (我的星图). It
is a private Circle that only your own devices are in, created automatically.
It carries invites between your devices, so **Add to Circle** works even when
two of your devices share no other Circle. You don't need to do anything with
it.

Opening it shows its **Star map** first: this computer in the middle and each
of your other devices as a star around it. A filled star is online, a dotted
ring is offline. Click a star to see which of your Circles that device is in,
and click **Add** next to any it is missing (or **Add all**) to bring it in. The
sky takes the shape of your identity mark: if your mark is a sun, your devices
orbit it like planets; if it is a galaxy, they ride its arms; and so on.

My constellation is still a Circle: its **#general** channel sits under its
name in the list, for notes and files you want on every device. To go back to
the star map from there, click **My constellation** again, or **Devices** at the
top.

Both devices need enoxian 0.20.1 or later.

## Pair with Suzent

`enox link` and Suzent's **Add device** speak the same protocol, so the four
words work across both:

- To add a Suzent computer from enoxian, run `enox link` and type the words in
  Suzent's **Join from another device**.
- To add this computer from Suzent, click **Add device** in Suzent and run
  `enox link <the four words>` here.

Both programs meet on the default pairing server. If Suzent shows an address
(on your network, or its relay), pass it too:

```sh
enox link atom cargo salsa civic --server 192.168.1.20:25314
```

If Suzent and enoxian run on the same computer, you don't need to pair them.
Whichever you set up first holds the identity: enoxian asks Suzent to vouch
for it, or Suzent offers to join enoxian's identity.

## Add your devices to a new Circle

A device you linked earlier does not follow you into Circles you create or
join later. You don't need an invite link for it: open the Circle, click
**Invite**, and click **Add** next to the device under **My devices**. It
joins by itself once it is online, usually within half a minute. Until then
it shows as sent, and you can take it back with **Undo**.

The invite travels through **My constellation**, a Circle that only your devices
are in, at the top of your Circle list. enoxian makes it and brings your
devices into it by itself. A device on an older version can't take the invite, so
send it a link instead. In a Circle where an admin approves each new member,
your device still waits for that approval.

Settings → **Sovereign identity** lists all your devices, whether each is
online, and how many of your Circles it is in.

## See and remove devices

Your identity keeps one list of devices, shared with Suzent:

```sh
enox identity devices
```

To remove a device for good, from any device with full control:

```sh
enox identity remove-device <fingerprint or name>
```

The devices it added go with it. Your other devices learn of the removal
through the Circles you share and through Suzent on the same computer. The
removed device leaves your identity when it sees the change. Two devices that
share neither only catch up when they next meet.

## Pair another device

Any device with full control can link the next one. A code pairs one device;
run `enox link` again for each additional machine.

Linking chains are limited to four hops from the user identity. If you reach
that limit, pair from a device closer to the original identity. A device that
already belongs to a different user identity will not be silently reassigned.

## Use your own pairing server

Name another server on both devices; the default one is tried as well:

```sh
enox link --server pair.example.com
enox link atom cargo salsa civic --server pair.example.com
```

Repeat `--server` for several. The device showing the code opens a mailbox on
each one it can reach, and the other device searches them all. The build's
default server is always included; add `--no-default-server` to meet only on
the ones you name.

Any `enox bootstrap serve` instance provides pairing. See
[hosting a relay](rendezvous-setup.md) for deployment. The server can observe
pairing activity and timing, but the exchanged identity data is encrypted.

## Recover without another device

The recovery phrase is shown when you create your identity and is not saved
for later display. Store it privately when it is created.

If you no longer have a working device, recovery uses:

```sh
enox identity link-user "<your-handle>" "<24-word-recovery-phrase>"
```

Use a trusted local terminal: the phrase is sensitive and may be retained in
shell history. Whenever a working device is available, prefer `enox link`.

Older installations may have saved a phrase locally. `enox identity show`
reports this. After preserving your own private copy, use:

```sh
enox identity forget-phrase
```

The command asks before removing the saved phrase. The device keeps its
identity and can still link new devices.

See [privacy and security](../concepts/security.md) for the broader access
model, or the [linking protocol](../development/reference/device-linking.md)
for implementation details.
