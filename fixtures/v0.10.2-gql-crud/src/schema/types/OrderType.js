const mongooseSchemaToGraphQLType = require('../../helpers/mongooseModelToGraphQLType');
const {Order} = require('../../models');

// The factory's second argument is the model imported under the type's name.
const Type = mongooseSchemaToGraphQLType('Order', Order, {});

module.exports = Type;
