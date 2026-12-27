# PowerPlanner

![PowerPlanner](static/dashboard.png)

## What Is It

A bit of unnecessary microtuning, probably.  It originated out of a PowerShell script I created when I noticed my CPU was always in turbo mode.  Notepad does not need 5.0GHz+ nor does the room require that much heat during the summer.

This is caused by a Windows 11 "feature" that checks your power plan and if your maximum CPU is set to 100%, that means "always in turbo mode" for Intel CPUs (unsure on AMDs, but probably).

The goal was a way to whitelist certain processes to dynamically elevate my plan to high performance when I needed it--msbuild, older games, etc.--and drop it back down for low CPU tasks.  That PowerShell script has mutated into a "I wonder how Rust works..." project.

So far, Rust works well!  I do admit to laughing at the `ok_or_else` and other somewhat snarky and threatening methods Rust has.

## Can I use this?

Yep, go for it.  Drag it down, ensure you have [Rust](https://rustup.rs/) and [Visual Studio's VC++](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist?view=msvc-170) and you should be good with `cargo build --release`

## Using PowerPlanner

- The plan bar and tray menu offer **Standard**, **High Performance**, and **Resume Auto**. Manual selection stays in effect until you resume automatic switching or exit.
- In **Watched Apps**, type in the add field to filter running apps by name or path. Use **+** to watch a running app, or **Add** to save the field as a rule: an executable name (`msbuild` becomes `msbuild.exe`), a whole-name wildcard (`pol_v*.exe`), or an explicit expression (`regex:^pol_v[0-9]+\.exe$`). Exact names and wildcards are case-insensitive.
- **Dashboard** and **Power Usage** offer rolling ranges up to 90 days. Coverage shows when samples were recorded. CPU energy and cost are estimates from recorded samples; gaps do not count toward plan time. **Recent Events** and its CSV export are separate from sample retention.
- Under **Settings → Automation**, choose **Register** to start PowerPlanner when you sign in, **Repair** if its path or task settings changed, or **Remove** to opt out. A protected legacy task may need to be removed by an administrator before you can register the current version.
- Scheduled monitoring retries unexpected exits up to three times, one minute apart. Automation shows the last recorded recovery. Manual launches do not retry. To stop monitoring without a retry, choose **Exit** rather than hiding the window.

Configuration, history, and `powerplanner.log` are stored in `%LOCALAPPDATA%\PowerPlanner`.

## Are you maintaining this?

As needed for personal use.

## Support PowerPlanner

If PowerPlanner is useful to you, feel free to buy me a cup of life--coffee!

<a href='https://ko-fi.com/W7W7VG6N' target='_blank'><img height='36' style='border:0px;height:36px;' src='https://storage.ko-fi.com/cdn/kofi6.png?v=6' border='0' alt='Buy Me a Coffee at ko-fi.com' /></a>