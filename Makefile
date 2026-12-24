PREFIX ?= /usr/local
BINDIR = $(PREFIX)/bin
SHARE = $(PREFIX)/share
POLKIT = /usr/share/polkit-1/actions
ID = io.github.Jarogniew13k.Sprzecior
BIN = target/release/sprzecior

.PHONY: build test demo install uninstall

build:
	cargo build --release

test:
	cargo test

# Podgląd na danych testowych, bez dostępu do sprzętu.
demo:
	cargo build
	python3 tools/demo-sysroot.py /tmp/sprzecior-demo --live & pid=$$!; sleep 1; \
	SPRZECIOR_SYSROOT=/tmp/sprzecior-demo target/debug/sprzecior; kill $$pid

# Najpierw „make”, potem „sudo make install”.
install:
	@test -x $(BIN) || { echo "Najpierw uruchom: make"; exit 1; }
	install -Dm755 $(BIN) $(DESTDIR)$(BINDIR)/sprzecior
	install -Dm644 data/$(ID).desktop $(DESTDIR)$(SHARE)/applications/$(ID).desktop
	install -Dm644 data/$(ID).metainfo.xml $(DESTDIR)$(SHARE)/metainfo/$(ID).metainfo.xml
	install -Dm644 data/icons/hicolor/scalable/apps/$(ID).svg $(DESTDIR)$(SHARE)/icons/hicolor/scalable/apps/$(ID).svg
	install -Dm644 data/icons/hicolor/symbolic/apps/$(ID)-symbolic.svg $(DESTDIR)$(SHARE)/icons/hicolor/symbolic/apps/$(ID)-symbolic.svg
	install -d $(DESTDIR)$(POLKIT)
	sed "s|@BINDIR@|$(BINDIR)|" data/$(ID).policy.in > $(DESTDIR)$(POLKIT)/$(ID).policy
	chmod 644 $(DESTDIR)$(POLKIT)/$(ID).policy
	-test -n "$(DESTDIR)" || gtk4-update-icon-cache -qtf $(SHARE)/icons/hicolor
	-test -n "$(DESTDIR)" || update-desktop-database -q $(SHARE)/applications

uninstall:
	rm -f $(DESTDIR)$(BINDIR)/sprzecior $(DESTDIR)$(POLKIT)/$(ID).policy
	rm -f $(DESTDIR)$(SHARE)/applications/$(ID).desktop $(DESTDIR)$(SHARE)/metainfo/$(ID).metainfo.xml
	rm -f $(DESTDIR)$(SHARE)/icons/hicolor/scalable/apps/$(ID).svg $(DESTDIR)$(SHARE)/icons/hicolor/symbolic/apps/$(ID)-symbolic.svg
