import unittest
from datetime import date

from booking import nights, overlaps, total


class BookingTest(unittest.TestCase):
    def test_counts_nights_not_days(self):
        self.assertEqual(nights(date(2027, 1, 10), date(2027, 1, 13)), 3)

    def test_total(self):
        self.assertEqual(total(date(2027, 1, 10), date(2027, 1, 13), 100), 300)

    def test_rejects_check_out_before_check_in(self):
        with self.assertRaises(ValueError):
            nights(date(2027, 1, 13), date(2027, 1, 10))

    def test_one_guest_can_arrive_the_day_another_leaves(self):
        first = (date(2027, 1, 10), date(2027, 1, 13))
        second = (date(2027, 1, 13), date(2027, 1, 15))
        self.assertFalse(overlaps(*first, *second))

    def test_overlap(self):
        first = (date(2027, 1, 10), date(2027, 1, 13))
        second = (date(2027, 1, 12), date(2027, 1, 15))
        self.assertTrue(overlaps(*first, *second))


if __name__ == "__main__":
    unittest.main()
