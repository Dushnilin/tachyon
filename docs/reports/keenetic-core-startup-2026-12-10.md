# Startup blocked by legacy NOTRACK cleanup

> Данный материал подготовлен в научно-технических целях.

This report concerns process lifecycle and firewall-helper compatibility. No production traffic interception is required to reproduce the Core startup failure.

## Observed on a router

- Device: Netcraze Ultra NC-1812 (shown as Keenetic Ultra by the panel).
- Firmware: KeeneticOS 5.2.0; panel build string `5.02.C.1.0-1`.
- Kernel: `4.9-ndm-6`, architecture `aarch64`.
- Entware: `iptables 1.4.21-6`, architecture `aarch64-3.10_kn`.
- Application: Tachyon Full `2.0.3-beta.10`, official Core `0.7.6-beta.4`.

Core did not process new connections or serve DNS. Existing connections outside Core continued. The Core log contained only its startup header. Repeated Core starts left five orphaned firewall helpers, each consuming CPU:

```text
iptables -t raw -D OUTPUT -m mark --mark 0x60000000/0x60000000 -j NOTRACK
```

After stopping Core, these helpers had PPID 1. Terminating only those helpers reduced total CPU to 8.4%, 2.0%, and 4.0% in three one-second observations. This is separate from the earlier RPDB-priority issue: priorities 97/98/99 and the new mark remained present in all 79 recorded routing snapshots.

The Entware target-loader problem can be reproduced by requesting help, without deleting any rule. `NOTRACK` help stalled in all three CPU-limited tests; the `CT` control completed in 25 ms. `strace` stopped producing syscalls immediately after loading `libxt_NOTRACK.so`, which resolves to `libxt_CT.so`. The Entware `NO_LEGACY` patch removes all NOTRACK registrations, including the current CT revision-2 alias. Both the built-in library and the dynamically loaded library export `libxt_CT_init`, including a preemptible constructor relocation. The source and ELF evidence support duplicate registration and a target-list cycle as the likely mechanism; the live stack was not inspected. The Entware packaging correction belongs in that project.

## Isolated Core reproduction

Use `tests/fixtures/core_cleanup_repro.py` with an official Linux binary. It creates a separate user/network namespace, enables only its private loopback, and supplies mock `nft`, `iptables`, and `ip6tables` commands on PATH. No actual firewall helper is invoked. A minimal configuration contains one loopback mixed inbound and a direct outbound; it contains no migrated policies.

```sh
python3 tests/fixtures/core_cleanup_repro.py /path/to/tachyon-core /path/to/results
```

The `absent` control makes cleanup helpers exit 1 immediately. The `stall` case makes exactly the legacy NOTRACK deletion helper sleep. A successful SOCKS5 greeting tests whether Core actually started serving, rather than merely creating a process. The test terminates Core, records surviving helpers, and finally kills the private process group.

| Official Core | Runs per case | Control readiness | Stalled-helper readiness by 7 s | Helpers surviving Core exit |
|---|---:|---:|---:|---:|
| 0.7.6-beta.4 | 3 | 3/3, 0.112–0.166 s | 0/3 | 1 in each stalled run |
| 0.7.6-beta.5 | 3 | 3/3, 0.109–0.165 s | 0/3 | 1 in each stalled run |

All fixture helpers were removed after observations. This establishes startup blocking reproduced with a minimal direct configuration, independently of the migrated configuration, and a child-process lifetime defect in both official releases. It does not establish behavior of an unpublished runtime fix.

## Required runtime correction

The current Core runtime source is not published in `Dushnilin/tachyon-core`; the Rust source there is the historical 0.1.2 snapshot. This PR supplies a reproduction and acceptance conditions, not a patch to unrelated historical runtime code.

- Bound both individual helper execution and the complete legacy-cleanup operation.
- On timeout or cancellation, terminate and reap the helper; do not leave it running after Core exits.
- Report the helper and cleanup failure explicitly. If safe startup cannot be established, fail promptly instead of leaving a process that appears active but cannot serve requests.
- Do not change the configured routing mark or packet-processing rules to hide this startup defect.

Acceptance: stalled cleanup produces a bounded, explicit outcome, Core shutdown leaves no helper, and the immediate-exit control continues serving. Validate the corresponding production fix with the same fixture and then on the affected Entware package.

## Related report and preparation error

The standalone Core report is tracked in [tachyon-core#94](https://github.com/Dushnilin/tachyon-core/issues/94). Pull requests are disabled in that repository. This report is submitted to Tachyon so the application maintainer has the integration failure, reproduction and acceptance criteria together.

The local handoff readiness check also had a separate defect: it accepted the Core process, configuration and firewall while `pipeline_nodes.dns_fakeip` was already `err`. Replaying that report now rejects the handoff. This explains late acceptance of the failed startup; it does not explain or cause the independent minimal-configuration Core failure. No repeated production cutover was performed for this investigation.
