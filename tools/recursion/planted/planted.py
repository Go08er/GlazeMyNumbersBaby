"""What recursion.py must find ("bad…") and must not ("good…")."""


def bad_direct(n):
    return n and bad_direct(n - 1)


def bad_one(n):
    return bad_two(n)


def bad_two(n):
    return [bad_one(m) for m in range(n)]


class Good:
    def good_start(self):
        return 1


class GoodToo(Good):
    def good_start(self):
        return super().good_start()

    def bad_method(self, n):
        return n and self.bad_method(n - 1)


def good_run(good_name):
    return good_name


def good_name():
    return good_run(1)
