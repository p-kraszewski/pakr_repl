/// Command tree shared by the router demo and its tests.
pub const ROOT_CMD: Command = Root(&[
    Cmd {
        command:     "help",
        description: Some("Display help"),
        next:        None,
    },
    Alias {
        alias:   "?",
        command: "help",
    },
    Cmd {
        command:     "quit",
        description: Some("Exit the router demo"),
        next:        None,
    },
    Alias {
        alias:   "exit",
        command: "quit",
    },
    Cmd {
        command:     "show",
        description: Some("Show router status or an interface"),
        next:        Some(&[
            EOL,
            Cmd {
                command:     "interface",
                description: Some("Show an interface"),
                next:        Some(&[Arg {
                    name:        "NAME",
                    description: Some("interface name"),
                    typ:         ArgType::Text,
                    default:     Some("INTERFACES"),
                    next:        None,
                }]),
            },
        ]),
    },
    Cmd {
        command:     "hostname",
        description: Some("Set the router hostname"),
        next:        Some(&[Arg {
            name:        "NAME",
            description: Some("router hostname"),
            typ:         ArgType::Text,
            default:     Some("HOSTNAMES"),
            next:        None,
        }]),
    },
    Cmd {
        command:     "interface",
        description: Some("Configure an interface"),
        next:        Some(&[Arg {
            name:        "NAME",
            description: Some("interface name"),
            typ:         ArgType::Text,
            default:     Some("INTERFACES"),
            next:        Some(&[
                Cmd {
                    command:     "address",
                    description: Some("Set an interface IPv4 address and prefix"),
                    next:        Some(&[Arg {
                        name:        "PREFIX",
                        description: Some("IPv4 address and prefix"),
                        typ:         ArgType::IpV4Cidr,
                        default:     None,
                        next:        None,
                    }]),
                },
                Alias {
                    alias:   "addr",
                    command: "address",
                },
                Cmd {
                    command:     "mac",
                    description: Some("Set the interface MAC address"),
                    next:        Some(&[Arg {
                        name:        "MAC",
                        description: Some("hardware address"),
                        typ:         ArgType::MAC,
                        default:     None,
                        next:        None,
                    }]),
                },
                Cmd {
                    command:     "mtu",
                    description: Some("Set the interface MTU"),
                    next:        Some(&[Arg {
                        name:        "MTU",
                        description: Some("bytes"),
                        typ:         ArgType::Int(576..=9000),
                        default:     None,
                        next:        None,
                    }]),
                },
                Cmd {
                    command:     "state",
                    description: Some("Set the interface state"),
                    next:        Some(&[Arg {
                        name:        "STATE",
                        description: Some("administrative state"),
                        typ:         ArgType::OneOf(&["up", "down"]),
                        default:     None,
                        next:        None,
                    }]),
                },
                Cmd {
                    command:     "enabled",
                    description: Some("Set whether the interface is enabled"),
                    next:        Some(&[Arg {
                        name:        "ENABLED",
                        description: Some("interface enabled"),
                        typ:         ArgType::Bool,
                        default:     None,
                        next:        None,
                    }]),
                },
            ]),
        }]),
    },
    Cmd {
        command:     "gateway",
        description: Some("Set the default gateway"),
        next:        Some(&[Arg {
            name:        "ADDRESS",
            description: Some("gateway IPv4 address"),
            typ:         ArgType::IpV4,
            default:     None,
            next:        None,
        }]),
    },
    Cmd {
        command:     "dns",
        description: Some("Set DNS servers"),
        next:        Some(&[Arg {
            name:        "SERVERS",
            description: Some("comma-separated distinct IPv4 addresses"),
            typ:         ArgType::IpV4List,
            default:     Some("DNS_SERVERS"),
            next:        None,
        }]),
    },
    Cmd {
        command:     "services",
        description: Some("Set enabled services"),
        next:        Some(&[Arg {
            name:        "SERVICES",
            description: Some("comma-separated services"),
            typ:         ArgType::AnyOf(&["dns", "dhcp", "ssh"]),
            default:     Some("SERVICES"),
            next:        None,
        }]),
    },
    Cmd {
        command:     "config",
        description: Some("Select configuration files and directories"),
        next:        Some(&[
            Cmd {
                command:     "import",
                description: Some("Select an existing configuration file"),
                next:        Some(&[Arg {
                    name:        "FILE",
                    description: Some("configuration file"),
                    typ:         ArgType::ExistingFile("CONFIG_ROOT", true),
                    default:     None,
                    next:        None,
                }]),
            },
            Cmd {
                command:     "export",
                description: Some("Select a new configuration file"),
                next:        Some(&[Arg {
                    name:        "FILE",
                    description: Some("configuration file"),
                    typ:         ArgType::NewFile("CONFIG_ROOT", true),
                    default:     None,
                    next:        None,
                }]),
            },
            Cmd {
                command:     "restore-directory",
                description: Some("Select an existing backup directory"),
                next:        Some(&[Arg {
                    name:        "DIRECTORY",
                    description: Some("backup directory"),
                    typ:         ArgType::ExistingDirectory("BACKUP_ROOT"),
                    default:     None,
                    next:        None,
                }]),
            },
            Cmd {
                command:     "backup-directory",
                description: Some("Select a new backup directory"),
                next:        Some(&[Arg {
                    name:        "DIRECTORY",
                    description: Some("backup directory"),
                    typ:         ArgType::NewDirectory("BACKUP_ROOT"),
                    default:     None,
                    next:        None,
                }]),
            },
        ]),
    },
]);
