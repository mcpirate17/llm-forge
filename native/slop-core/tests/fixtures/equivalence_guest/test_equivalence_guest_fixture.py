import pytest
import torch
from equivalence_guest_fixture import (
    Lane,
    Scale,
    beside_infinity,
    consume,
    inert,
    largest,
    listed,
    load_bearing,
    refuse,
    refuse_by_sign,
    root,
    share,
    whole,
    zero_negatives,
)


def test_drives_real_inputs():
    assert load_bearing(torch.tensor([-2.0])).item() == 0.0
    assert inert(torch.tensor([1.0])).item() == 1.0


def test_method():
    assert Lane().forward(torch.tensor([-2.0])).item() == 0.0


def test_guards_against_nan():
    assert root(torch.tensor([-1.0, 4.0])).tolist() == [0.0, 2.0]
    assert share(torch.zeros(3)).tolist() == [0.0, 0.0, 0.0]


def test_a_change_beside_infinity():
    inf = float("inf")
    assert beside_infinity(torch.tensor([inf, -2.0])).tolist() == [inf, 0.0]


def test_each_kind_of_method():
    lane, x = Lane(), torch.tensor([-2.0, 1.0])
    assert lane.fixed(x).tolist() == Lane.fixed(x).tolist() == [0.0, 1.0]
    assert lane.made(x).tolist() == Lane.made(x).tolist() == [0.0, 1.0]
    lane.x = x
    assert lane.floor.tolist() == [0.0, 1.0]
    lane.keep(x)
    assert lane.x.tolist() == [0.0, 1.0]


def test_a_change_made_in_place():
    x = torch.tensor([-2.0, 1.0])
    zero_negatives(x)
    assert x.tolist() == [0.0, 1.0]


def test_whole_numbers():
    assert whole(torch.tensor([-2, 1])).tolist() == [0, 1]


def test_positive_numbers_only():
    x = torch.tensor([1.0])
    assert largest([x, "name"]).item() == 1.0
    assert listed(x=x).item() == 1.0
    assert Scale()(torch.tensor([1])).item() == 1.0


def test_an_argument_that_cannot_be_copied():
    assert consume(i for i in range(3)) == 3


def test_a_function_that_only_raises():
    for function in (refuse, refuse_by_sign):
        with pytest.raises(ValueError):
            function(torch.tensor(-1.0))
