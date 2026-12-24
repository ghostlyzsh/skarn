#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    uint64_t type;
    uint64_t value;
} AnyValue;
enum {
    TYPE_VOID = 0,
    TYPE_NUMBER = 1,
    TYPE_TEXT = 2,
    TYPE_BOOL = 3,
};

double as_double(uint64_t value) {
    double result;
    _Static_assert(sizeof(uint64_t) == sizeof(double), "Size mismatch");
    memcpy(&result, &value, sizeof(double));
    return result;
}
uint64_t as_uint64(double value) {
    uint64_t result;
    _Static_assert(sizeof(uint64_t) == sizeof(double), "Size mismatch");
    memcpy(&result, &value, sizeof(double));
    return result;
}
AnyValue dynamic_add(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(as_double(lhs_value) + as_double(rhs_value));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_sub(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(as_double(lhs_value) - as_double(rhs_value));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_mul(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(as_double(lhs_value) * as_double(rhs_value));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_div(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(as_double(lhs_value) / as_double(rhs_value));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_mod(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(__builtin_fmod(as_double(lhs_value), as_double(rhs_value)));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_neg(uint64_t rhs_type, uint64_t rhs_value) {
    if (rhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_NUMBER;
        result.value = as_uint64(-as_double(rhs_value));
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_not(uint64_t rhs_type, uint64_t rhs_value) {
    if (rhs_type == TYPE_BOOL) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = rhs_value != 0 ? 0 : 1;
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_gt(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = as_double(lhs_value) > as_double(rhs_value);
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_lt(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = as_double(lhs_value) < as_double(rhs_value);
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_gteq(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = as_double(lhs_value) >= as_double(rhs_value);
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_lteq(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type && lhs_type == TYPE_NUMBER) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = as_double(lhs_value) <= as_double(rhs_value);
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_eq(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = lhs_value == rhs_value;
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}
AnyValue dynamic_ne(uint64_t lhs_type, uint64_t lhs_value, uint64_t rhs_type, uint64_t rhs_value) {
    if (lhs_type == rhs_type) {
        AnyValue result;
        result.type = TYPE_BOOL;
        result.value = lhs_value != rhs_value;
        return result;
    }
    AnyValue result;
    result.type = TYPE_VOID;
    result.value = 0;
    return result;
}


void array_out_of_bounds(uint64_t index, uint64_t size) {
    printf("Array index out of bounds: index %ld, len %ld \n", index, size);
    exit(1);
}
void expected_bool(uint64_t type_id) {
    printf("Type error: expected bool, got %ld \n", type_id);
    exit(1);
}