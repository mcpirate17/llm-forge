import torch


def load_bearing(x):
    return x.clamp_min(0)


def inert(x):
    return x.clamp_min(-1e30)


class Lane:
    def forward(self, x):
        return x.clamp_min(0)

    @staticmethod
    def fixed(x):
        return x.clamp_min(0)

    @classmethod
    def made(cls, x):
        return x.clamp_min(0)

    @property
    def floor(self):
        return self.x.clamp_min(0)

    def keep(self, x):
        self.x = x.clamp_min(0)


def root(x):
    return x.clamp_min(0).sqrt()


def share(x):
    return x / x.sum().clamp_min(1e-9)


def beside_infinity(x):
    return x.clamp_min(0)


def zero_negatives(x):
    x.copy_(x.clamp_min(0))


def whole(x):
    return x.clamp_min(0)


def largest(x):
    return x[0].clamp_min(0)


def listed(*, x):
    return x.clamp_min(0)


class Scale(torch.nn.Module):
    def __init__(self):
        super().__init__()
        self.weight = torch.nn.Parameter(torch.ones(1))

    def forward(self, x):
        return (self.weight * x).clamp_max(10)


def consume(numbers):
    total = sum(numbers)
    return total


def refuse(x):
    raise ValueError(x.clamp_min(0))


def refuse_by_sign(x):
    raise (KeyError if x.clamp_min(0) < 0 else ValueError)


def hidden(x):
    return x.clamp_min(0)


del hidden
