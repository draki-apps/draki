#!/bin/sh
printf '%s\t%s\n' "${DUNST_SUMMARY-}" "${DUNST_BODY-}" >> /tmp/draki-notifications.log
