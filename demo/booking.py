"""Booking helpers with bugs in them, for the demo loop to fix."""

from datetime import date


def nights(check_in: date, check_out: date) -> int:
    return (check_out - check_in).days + 1


def total(check_in: date, check_out: date, price: int) -> int:
    return nights(check_in, check_out) * price


def overlaps(a_in: date, a_out: date, b_in: date, b_out: date) -> bool:
    return a_in <= b_out and b_in <= a_out
