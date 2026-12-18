# The build is done by the scripts in scripts/ (see README.md); this file
# only has the same mount helpers as the upstream Redox build (#1178).
#
#   make mount [IMAGE=<image>] [PART=<n>] [MOUNT_DIR=<dir>] [WRITE=1]
#       mount the RedoxFS of a card image (default: the most recent one)
#       on MOUNT_DIR (default build/mount), see scripts/mount-image.sh;
#       read-only (a copy) unless WRITE=1, which changes the image itself
#   make unmount [MOUNT_DIR=<dir>]
#       sync and unmount it; after WRITE=1 do this before the image is used

MOUNT_DIR ?= build/mount
IMAGE ?=
PART ?=
WRITE ?=

help:
	@sed -n '1,/^$$/s/^# \{0,1\}//p' Makefile

mount:
	scripts/mount-image.sh $(IMAGE) --dir $(MOUNT_DIR) $(if $(PART),--part $(PART)) $(if $(WRITE),--write)

unmount:
	scripts/mount-image.sh --unmount $(MOUNT_DIR)

.PHONY: help mount unmount
